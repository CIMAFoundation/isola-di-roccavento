# Isola di Roccavento

Gioco strategico in tempo reale sugli incendi boschivi, per chiunque apra la pagina web o scarichi la versione desktop: italiano, mouse, trackpad o touch.

Un incendio simulato con PROPAGATOR minaccia i borghi di un'isola immaginaria. Dopo una prova guidata, il giocatore affronta un nuovo incendio. Il tempo scorre veloce. Con la **pausa** chiede la previsione all'esperto, sposta le squadre sugli esagoni ed evacua i borghi, uno alla volta. Alla fine riceve le stelle (persone, case, ettari) contro lo stesso incendio senza ordini, e c'è la classifica del giorno.

```
cargo run -p game --release                       # il gioco (desktop)
bash scripts/run_game.sh                         # finestra: F5 ricompila e riavvia
cargo test --release -p rocca                     # test del motore
TRACCIA=1 cargo run --release -p rocca -- tutorial  # il tutorial, headless
```

Durante lo sviluppo, `bash scripts/run_game.sh` conserva posizione sul monitor
e dimensioni della finestra, anche tra avvii separati. **F5** ricompila i sorgenti
locali e riapre il gioco; la partita riparte dall'inizio. Chiudere la finestra
termina anche il launcher. La geometria è salvata in `target/session-window.json`:
eliminare quel file per ripartire dalla posizione predefinita. `ROCCA_SIZE`
ha precedenza sulle dimensioni salvate. Non occorre fare commit o pull.

Le **immagini comparative degli scenari** si generano con
[`tools/factory/scenario_images.py`](tools/factory/scenario_images.py): tre PNG
con terreno, strade, innesco, vento, arrivi del fuoco e impatti sui borghi, alla
stessa scala e con seme 2. I dati vengono dalla simulazione senza ordini,
esportata da `crates/rocca/examples/scenario_maps.rs`. Tutto avviene senza aprire
finestre, riavviare il gioco o sottrarre il focus all'utente. Comandi, dati necessari e
cartella di uscita nella [guida della suite](tools/factory/SCENARI.md#immagini-comparative-senza-aprire-il-session).

- Regole: [`docs/01-GIOCO.md`](docs/01-GIOCO.md).
- Territorio e incendi: [`docs/02-TERRITORIO.md`](docs/02-TERRITORIO.md).
- Fasi e prove: [`docs/03-VERIFICHE.md`](docs/03-VERIFICHE.md).
- Lavoro aperto: [`docs/TODO.md`](docs/TODO.md).
- Versione browser: [`docs/web.md`](docs/web.md).
- Istruzioni per i coding agent: [`CLAUDE.md`](CLAUDE.md).

Il territorio è immaginario. Nella realtà si seguono le indicazioni delle autorità.
