// The plants' shadow pass (`vegetation/render.rs`): depth only, into the
// sun's cascades, with the same placement, sway and fire state as the main
// pass (`plant_common.wesl`), so a plant that is gone casts nothing. Where
// the leaf cards are cut out (`PLANT_CUTOUT`) a card casts the shadow of its
// leaves, not of its quad. Without the GPU's unclipped depth (WebGL2) the
// depth of what stands nearer the sun than the cascade is written by hand,
// as Bevy's prepass does.

import bevy_pbr::render::view_transformations::{position_world_to_clip, direction_view_to_world};
import game::shaders::plant_common::{atlas, atlas_sampler, PlantVertex, face_view, view_side, sample_views, place, card_hidden, GONE, ALPHA_CUT, kind_leaf, hole_at, burn_gone};

struct ShadowOut {
    @location(6) @interpolate(flat) frames: vec3<f32>,
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) kind: f32,
    // the fire at the vertex: where it is, the plant's burn and the climb
    // (`Placed`), so the leaves the front ate cast no shadow
    @location(3) world: vec3<f32>,
    @location(4) fire: vec2<f32>,
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    @location(2) unclipped_depth: f32,
}

@vertex
fn vertex(v: PlantVertex) -> ShadowOut {
    var out: ShadowOut;
    let toward = normalize(direction_view_to_world(vec3<f32>(0.0, 0.0, 1.0)));
    let q = face_view(v, toward);
    let p = place(q.vertex);

    var clip = position_world_to_clip(p.world);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = clip.z;
        clip.z = min(clip.z, 1.0);
    }
    // the view's backward axis: toward the sun in its cascades

    out.clip = select(clip, GONE, p.gone || card_hidden(v, toward));
    out.uv = q.uv;
    out.frames = q.frames;
    out.kind = v.normal.w;
    out.world = p.world;
    out.fire = vec2<f32>(p.burn, p.climb);
    return out;
}

fn cut(in: ShadowOut) {
    @if(PLANT_CUTOUT) {
        var a = textureSample(atlas, atlas_sampler, in.uv).a;
        let mip = clamp(log2(max(1.0, view_side() * max(length(dpdx(in.uv)), length(dpdy(in.uv))))), 0.0, 4.0);
        if in.frames.z > 0.0 {
            a = sample_views(in.frames, in.uv, mip, 0.0).a;
        }
        if kind_leaf(in.kind) && a < ALPHA_CUT {
            discard;
        }
        // as the main pass: a burning crown's eaten leaves are holes
        // (`plants.wesl`), at the scale of a shadow texel
        let burning = in.fire.x >= 0.0 && in.fire.x <= 1.0;
        if kind_leaf(in.kind) && burning && hole_at(in.world, 0.5) < burn_gone(in.world, clamp(in.fire.y, 0.0, 1.0)) {
            discard;
        }
    }
}

@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
@fragment
fn fragment(in: ShadowOut) -> @builtin(frag_depth) f32 {
    cut(in);
    return in.unclipped_depth;
}
@else
@fragment
fn fragment(in: ShadowOut) {
    cut(in);
}
