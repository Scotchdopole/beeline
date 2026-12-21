# Phase 1 prototypes (throwaway)

Not product code. Kept as evidence for `docs/decisions.md` and as a reference for Phase 2/3.

## winkey-hook

Proves a lone Win-key tap can be captured without opening Start, while Win+combos keep working (ADR-001).

```powershell
cd spikes\winkey-hook
cargo run --release -- selftest suppress   # automated: synthetic key presses (briefly opens Start once for a baseline)
cargo run --release -- interactive 30      # 30 s: tap Win yourself (Start must NOT open), try Win+E (must work)
```

## acrylic-window

Proves Slint + software renderer + native DWM acrylic, and measures memory (ADR-002).

```powershell
cd spikes\acrylic-window
cargo run --release -- 4 10   # visible 4 s after 10 hide/show cycles
```

## rounded-backdrop (Phase 2)

Proves a 24 px rounded, live-blurred panel with shadow: a composition backdrop window under an owned Slint window (ADR-006).

```powershell
cd spikes\rounded-backdrop
cargo run --release -- 4 10   # visible 4 s after 10 hide/show cycles
$env:BEE_SOLID = "1"; cargo run --release -- 4 2   # solid fallback
```
