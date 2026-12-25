<p align="center">
  <img src="docs/hero-banner.jpg" alt="Cutting Room — Edit, Review, Thumbnails, Export" width="100%">
</p>

<h1 align="center">Cutting Room</h1>

<p align="center">
  <strong>A tiny, no-bloat YouTube video studio in one ~9 MB desktop app.</strong><br>
  Edit · Grease Pencil Review · Thumbnails &amp; Shorts Covers · Colab GPU Renders · AI Agent (MCP)
</p>

<p align="center">
  <img alt="Language: Rust" src="https://img.shields.io/badge/built%20with-Rust%20%2B%20egui-FF6B5B?style=flat-square">
  <img alt="Memory: ~37 MB idle" src="https://img.shields.io/badge/RAM-~37%20MB%20open-2DD4BF?style=flat-square">
  <img alt="Video: FFmpeg" src="https://img.shields.io/badge/video-FFmpeg-FBBF24?style=flat-square">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-94A3B8?style=flat-square">
</p>

---

**Cutting Room** puts a simple video editor, a frame-by-frame Grease Pencil review tool, a thumbnail/Shorts-cover maker, and an export hub inside **one fast window** — all reading and writing the same `project.json`.

No Electron. No web view. No bloated 2 GB install. Just pure Rust drawn straight to the window with [egui](https://github.com/emilk/egui), FFmpeg for video, and direct sound output — with all 13 bundled fonts baked right into the `.exe`.

> **Quick-Start Tour** — scroll down for the visual guide, Google Colab GPU renders, and plugging in Claude / AI agents via MCP!

---

## 🎬 The 4-Tab Workflow

<p align="center">
  <img src="docs/workflow-guide.jpg" alt="Cutting Room 4-tab workflow: Edit, Review, Thumbnails, Export" width="100%">
</p>

| Tab | What you do there | Killer shortcut |
|---|---|---|
| **1. Edit** | Drop in footage, pictures, and music. Trim, split, reorder, add fades, and layer crisp text titles. Hit **Render video** for MP4 via FFmpeg. | `Space` play/pause · `S` split · `T` text |
| **2. Review** | Open any render or clip, draw straight on the frame with the **Grease Pencil**, tag verdicts, and pin notes to moments or ranges. Notes from your newest render show right on the Edit timeline (and dim once the edit changes!). | `M` mark moment · `I`/`O` range · `Ctrl+Enter` save note |
| **3. Thumbnails** | Build multiple **1280×720** thumbnails or **1080×1920** vertical Shorts/Reels/TikTok covers per project. Includes templates, A/B duplicates, and realistic **YouTube previews** (Home, Search, Up Next, Phone, Shorts shelves, light & dark themes). | `Ctrl+V` paste image · Arrows nudge (`Shift` = 10 px) |
| **4. Export** | Everything your project outputs in one tidy drawer: renders, JPG (< 2 MB) or PNG thumbnails, review packs (`notes.md`, `notes.json`, marked-up frames, clips, optional `.zip`), `summary.md` chapter ideas, and Colab packs. | One-click **Bring it in** for Colab outputs |

### Shapes, Framing & Quality
- **Project shape:** Pick **Landscape 16:9**, **Vertical 9:16 (Shorts)**, or **Square 1:1** (with nothing selected in the editor). Preview, titles, and renders all follow automatically.
- **Mixed aspect ratios:** Fit clips with black bars, float them over a **blurred copy of themselves** (default for vertical projects!), or fill & crop — then drag directly in the preview to pick the exact framing.
- **Output sizes:** `480p` → `540p` → `720p` → `900p` → `1080p` → `1440p (2K)` → `2160p (4K)` (vertical runs `480×854` up to `2160×3840`).
- **Quality & audio:** Six CRF steps from **Maximum (CRF 12)** to **Draft (CRF 28)**, five encode speeds (*Fastest* → *Slowest*), and audio from `128k` to `320k`.

---

## ⚡ Superpowers

<p align="center">
  <img src="docs/superpowers.jpg" alt="One project.json powering local editing, Colab GPUs, and AI agent MCP tools" width="100%">
</p>

### 1. Featherweight Memory Footprint
Measured on the bench project (four clips, title, music), private memory of the app plus FFmpeg helpers:

| State | App only | With FFmpeg helpers |
|---|---|---|
| Welcome screen | ~32 MB | 32 MB |
| Editing (project open) | ~37 MB | 37 MB |
| Editing (playing) | ~60 MB | ~120 MB |
| Review / Thumbnails / Export | 25–55 MB | same |
| Rendering | ~40 MB | ~700 MB (`x264` encoder) |

*(For comparison, an HTML/browser prototype used ~90 MB at the welcome screen and ~165 MB while playing.)*

How it stays so light:
- No browser engine — frames blit straight into the window on the CPU.
- FFmpeg decodes previews at **display size only** (never full 4K for a tiny box), with minimal threads. Only the current clip and next clip decode.
- Leaving a tab immediately releases its decoders, audio, and cached frames.

### 2. Free/Cheap Long Renders on Google Colab
Hit **Render on Colab…** in the Render dialog or Export tab (Cutting Room automatically suggests it for edits bigger than ~10 minutes of 1080p30).

It creates a portable **Colab pack**:
- Copies of only the media files used in the edit (each file once; unchanged files aren't re-copied when you rebuild)
- `job.json` + `filter.txt` — the exact same FFmpeg render with portable relative paths
- `render.py` — standard-library Python that verifies every file synced, grabs a recent Linux FFmpeg, and picks the fastest encoder automatically: GPU decode+encode (`NVDEC` + `h264_nvenc`) → GPU encode → CPU (`libx264`)
- `Render on Colab.ipynb` — ready-to-run notebook

**Best GPU picks in Colab** (*Runtime → Change runtime type*):
- **Free tier:** `T4` GPU
- **Compute units:** `L4` GPU (toggle **High-RAM** if offered for extra CPU cores)
- **Skip `A100` / `H100`:** they have no hardware video encoder, so they cost more and render no faster than a `T4`!

With Google Drive for desktop, the pack drops straight into `My Drive/Cutting Room Colab`. Once Drive finishes syncing back, click **Export → Colab packs → Bring it in** — it's tagged *Colab* and stays linked to the edit. *(And `python render.py` also works standalone on any machine with Python 3 + FFmpeg 5+.)*

### 3. Let an AI Agent Edit With You (MCP)
`cutting-room-agent.exe` exposes **22 editing tools** with no window required — list/create/read projects, import media, add/trim/split/move/cut clips, add titles & music, change shape/size, read review notes, detect silences, grab frames, render, and undo.

Register it as an MCP server (example for Claude Code):

```powershell
claude mcp add --scope user cutting-room -- "C:\path\to\cutting-room-agent.exe" mcp
```

Or call it straight from the command line (outputs JSON):

```powershell
cutting-room-agent tools
cutting-room-agent help cut-ranges
cutting-room-agent get-project --project "My Video"
cutting-room-agent cut-ranges --project "My Video" --ranges "[{\"start\":12,\"end\":20}]"
cutting-room-agent get-frames --project "My Video" --times 3 --times 14.5 --save frames
cutting-room-agent render --project "My Video" --quality draft
```

- **Live co-editing:** keep the app open! Agent edits appear inside ~1 second, and `Ctrl+Z` undoes them. If you both touch the same list at the exact same instant, **your edit wins**.
- **Guardrails:** writes only inside project folders, never touches source footage, never overwrites finished videos, and never modifies review notes or thumbnails.
- **Privacy:** the binary sends **nothing** over the network on its own. Anything returned (filenames, titles, notes, frames) only goes to the agent you connected.
- **Current limits:** silence detection measures volume (no speech transcript yet); renders stop if the agent session closes.

---

## 🛠️ Quick Start (Build from Source)

### Requirements
- **Windows 10 or 11**
- **FFmpeg + ffprobe** (auto-detected on `PATH`, WinGet, Scoop, Chocolatey, or set manually in Settings):
  ```powershell
  winget install Gyan.FFmpeg
  ```
- **Rust** + **Visual Studio Build Tools** (*"Desktop development with C++"*):
  ```powershell
  winget install Rustlang.Rustup
  ```

### Build & Run
```powershell
git clone https://github.com/calvin-codes-gpt/cutting-room.git
cd cutting-room

cargo build --release -p cutting-room   # target/release/cutting-room.exe
cargo build --release -p cr-agent       # target/release/cutting-room-agent.exe

cargo run --release -p cutting-room -- "C:\path\to\My Video"
```

> **Windows 260-char path tip:** If you hit `LNK1104: cannot open file`, build from a shorter folder or set `CARGO_TARGET_DIR=C:\build\cr`.
>
> **Isolated test profile:** Set `CUTTING_ROOM_USERDATA` to a custom folder to keep settings and recent projects separate.

### Run Tests & Sample Projects
```powershell
cargo test --release --workspace
```
Tests needing FFmpeg skip quietly if FFmpeg isn't installed. Colab pack tests also need Python 3.

Generate a sample project or quick test renders:
```powershell
cargo run --release -p cr-core --example bench_project -- ".\demo-project"
cargo run --release -p cr-core --example test_render -- ".\demo-renders"
```

---

## ⌨️ Keyboard Shortcuts

| Tab | Shortcuts |
|---|---|
| **Edit** | `Space` play/pause · `S` split · `T` add text · `Del` delete · `Ctrl+D` duplicate · `Ctrl+Z` / `Ctrl+Y` undo/redo · `←`/`→` step frame (`Shift`: 1 s) · `Home`/`End` · `Ctrl+wheel` zoom · `Esc` deselect |
| **Review** | `Space` · `M` mark moment · `I`/`O` mark section · `,`/`.` step frame · `[`/`]` jump notes · `Ctrl+Enter` save note · `Esc` cancel |
| **Thumbnails** | `Ctrl+V` paste picture/files · Arrows nudge (`Shift`: 10 px) · `Del` · `Ctrl+D` · `Ctrl+Z` / `Ctrl+Shift+Z` |

*Projects auto-save as you work.*

---

## 📁 Project Folder & Code Layout

```text
My Video/
├── project.json   # edit, review notes, and thumbnails
├── assets/        # pictures used inside thumbnails
├── review/        # frames captured while reviewing
├── exports/       # renders, thumbnails, review packs, summary, colab packs
└── .cache/        # text overlays rendered for FFmpeg
```
*(Source footage stays where it lives on disk — linked by path, with relinking in the media bin if moved.)*

**Six-crate Cargo workspace:**
- `core` (`cr-core`) — headless formats, settings, FFmpeg filter graph & probing, Colab packs (`colab/render.py`), text layout (`rustybuzz` + `tiny-skia`)
- `ui` (`cr-ui`) — shared theme, fonts, widgets, state/event queue, FFmpeg decoders, sound mixer, CPU blit helper (`gfx`)
- `review` (`cr-review`) — Grease Pencil Review tab & review pack exports
- `thumbs` (`cr-thumbs`) — Thumbnails tab, renderer, YouTube preview & exports
- `app` (`cutting-room`) — `winit`/`softbuffer` window loop, shell, Edit tab, Export tab, Render/Colab/Settings dialogs
- `agent` (`cr-agent`) — `cutting-room-agent` CLI & MCP server (`tools.rs` defines the shared table)

---

## 📄 License
- Source code: [MIT License](LICENSE)
- Bundled fonts (`assets/fonts/`): **SIL Open Font License** — see each `OFL-*.txt` file in `assets/fonts/`.
