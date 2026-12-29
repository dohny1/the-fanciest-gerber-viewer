<img src="crates/app/assets/icon.png" width="96" align="right" alt="">

# The fanciest gerber viewer

Opens PCB manufacturing packages (gerbers, drills, BOM and placement files; a zip, a folder or loose files), shows them, and compares two of them. A desktop app written in Rust with egui and wgpu. Everything stays on your computer.

## What it does

- **Layers:** show, hide, set transparency, measure, look from below.
- **Multiview:** Ctrl+click layers in the list, then press `V`. Each gets its own pane, with linked zoom and pan.
- **X-ray:** press `Q` to see through all copper layers, with separate transparency for tracks, zones and pads.
- **Nets:** click copper to highlight its net on every layer, or pick it from the list. Uses the net names in Gerber X2 files. Without names it follows the copper through plated holes.
- **Compare:** finds changed shapes, holes, parts and connections between two packages, and exports a report.
- **Parts:** table of BOM and placement data, checked against the board.

`Ctrl+K` searches every command.

## Build

```
cargo build --release -p gerber-viewer
target/release/gerber-viewer [original] [changed]
```

`fab-cli` contains the comparison as a command line program.

## Good to know

Gerber files do not mark what is a zone. Filled regions count as zones and drawn lines as tracks, so zones that an old program filled with lines show up as tracks.
