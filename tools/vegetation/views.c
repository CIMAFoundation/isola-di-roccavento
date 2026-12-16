// Orthographic z-buffer for bake_views.py. Source is the little-endian
// packed ScanVertex from to_game.py. Each scan gets two rows of 32 frames.
// RGB in row two is encoded sRGB so the GPU decodes linear normal XY
// (in the bake camera, Z positive) and signed depth. Both rows share alpha.
#include <math.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct {
    float p[3];
    int8_t n[3], leaf;
    float uv[2];
    uint8_t rgb[4];
    int8_t a[4], b[4];
} Vertex;
typedef struct { float x, y, z; } Vec;
static float dot(Vec a, Vec b) { return a.x*b.x + a.y*b.y + a.z*b.z; }
static Vec axis(const int8_t *a) { return (Vec){a[0]/127.f,a[1]/127.f,a[2]/127.f}; }
static uint8_t encode(float x) {
    x = fminf(1, fmaxf(0,x));
    return roundf(255 * (x < .0031308f ? 12.92f*x : 1.055f*powf(x,1/2.4f)-.055f));
}
#define STRIDE (32 * SIDE)
void bake(Vertex *v, int count, int ni, uint8_t *cards, uint8_t *out) {
    uint16_t *idx = (uint16_t *)(v+count);
    Vec *q = malloc(count*sizeof(Vec));
    float radius = 0;
    for (int i=0;i<count;i++) {
        Vec p = {v[i].p[0],v[i].p[1]-.5f,v[i].p[2]};
        radius = fmaxf(radius,sqrtf(dot(p,p)));
    }
    radius *= 1.05f;
    for (int frame=0;frame<32;frame++) {
        float a = (frame%8)*.7853981634f, e = (frame/8)*.5235987756f;
        Vec right = {cosf(a),0,-sinf(a)}, up = {-sinf(a)*sinf(e),cosf(e),-cosf(a)*sinf(e)};
        Vec eye = {sinf(a)*cosf(e),sinf(e),cosf(a)*cosf(e)};
        float depth[SIDE*SIDE];
        for (int i=0;i<SIDE*SIDE;i++) depth[i]=-2;
        for (int i=0;i<count;i++) {
            Vec p = {v[i].p[0],v[i].p[1]-.5f,v[i].p[2]};
            q[i]=(Vec){(SIDE-1)*.5f+SIDE*.5f*dot(p,right)/radius,(SIDE-1)*.5f-SIDE*.5f*dot(p,up)/radius,dot(p,eye)/radius};
        }
        for (int t=0;t<ni;t+=3) {
            int i=idx[t], j=idx[t+1], k=idx[t+2];
            Vec r=axis(v[i].a), u=axis(v[i].b);
            Vec n={r.y*u.z-r.z*u.y,r.z*u.x-r.x*u.z,r.x*u.y-r.y*u.x};
            if (fabsf(dot(n,eye))+1e-6f < fmaxf(fabsf(dot(r,eye)),fabsf(dot(u,eye)))) continue;
            Vec p=q[i], b=q[j], c=q[k];
            float det=(b.x-p.x)*(c.y-p.y)-(c.x-p.x)*(b.y-p.y);
            if (fabsf(det)<1e-8f) continue;
            for (int y=ceilf(fminf(p.y,fminf(b.y,c.y)));y<=fmaxf(p.y,fmaxf(b.y,c.y));y++)
            for (int x=ceilf(fminf(p.x,fminf(b.x,c.x)));x<=fmaxf(p.x,fmaxf(b.x,c.x));x++) {
                float h=((x-p.x)*(c.y-p.y)-(y-p.y)*(c.x-p.x))/det;
                float l=((y-p.y)*(b.x-p.x)-(x-p.x)*(b.y-p.y))/det, g=1-h-l;
                if (g<0 || h<0 || l<0) continue;
                float z=g*p.z+h*b.z+l*c.z;
                if (z<=depth[y*SIDE+x]) continue;
                #define ATTR(f) (g*v[i].f+h*v[j].f+l*v[k].f)
                uint8_t *dst=out+4*(y*STRIDE+frame*SIDE+x);
                if (v[i].leaf) {
                    int s=fminf(4095,fmaxf(0,4096*ATTR(uv[0]))), w=fminf(4095,fmaxf(0,4096*ATTR(uv[1])));
                    uint8_t *tex=cards+4*(4096*w+s);
                    if (tex[3]<128) continue;
                    for (int d=0;d<3;d++) dst[d]=tex[d];
                } else for (int d=0;d<3;d++) dst[d]=encode(ATTR(rgb[d])/255.f);
                depth[y*SIDE+x]=z;
                dst[3]=255;
                dst+=4*STRIDE*SIDE;
                Vec normal={ATTR(n[0]),ATTR(n[1]),ATTR(n[2])};
                float scale=.5f/fmaxf(1,sqrtf(dot(normal,normal)));
                dst[0]=encode(.5f+scale*dot(normal,right));
                dst[1]=encode(.5f+scale*dot(normal,up));
                dst[2]=encode(.5f+.5f*z);
                dst[3]=255;
            }
        }
    }
    free(q);
}
