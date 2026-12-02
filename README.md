# Legion RGB Control

Legion RGB Control is a tool for controlling the RGB backlight on Lenovo Legion, Lenovo LOQ and Ideapad laptops.

## Download
Builds are available on the [releases tab](https://github.com/KnightroParth/legion-keyboard-custom/releases).
Based on 4JX's [L5P-Keyboard-RGB](https://github.com/4JX/L5P-Keyboard-RGB)

## Available Effects
- **Static**: Selected colors stay constant.
- **Breath**: Pulses with selected colors.
- **Smooth**: Smooth transitions between colors.
- **Wave (Left/Right)**: Classic wave effect.
- **Lightning**: Random flashes of light.
- **AmbientLight**: Reacts to screen content.
- **SmoothWave**: Smooth wave implementation.
- **Swipe**: Transitions colors from side to side.
- **Ripple / RippleLit**: Interactive ripple effects.
- **Audio Visualizer**: Reacts to system audio.
- **Frequency Visualizer**: High-detail audio visualizer.
- **System Monitor**: Displays CPU/RAM usage.
- **WPM Heat Map**: Displays typing speed.
- **Fire / Ocean Wave / Meteor**: Environmental effects.
- **Pomodoro**: Productivity timer.

## Screenshots

| Effects & Profiles | Shortcut Slots | Zone Animation Studio |
|---|---|---|
| ![Effects and profiles](docs/screenshots/effects-and-profiles.png) | ![Shortcut slots](docs/screenshots/shortcut-slots.png) | ![Zone animation studio](docs/screenshots/zone-animation-studio.png) |

## Shortcut Slots and Zone Animations
- **Super + Space** (Linux, X11) cycles four configurable slots, then turns the lighting off, then starts again at slot 1. Each slot can be a saved profile or a zone animation. It works while the window is hidden in the tray.
- **Zone Animation Studio** builds frame-by-frame animations for the four keyboard zones (colours, duration, fades, loop, undo/redo) and can assign them to a slot.
- 4-zone keyboards light whole zones, not single keys, so text and per-key drawings are not possible on them.
- `legion-kb-rgb daemon` keeps the lighting and the shortcut working with the app closed; run it as a systemd user service (see the doc below).
- **Super + Shift + Space** steps the keyboard brightness: Bright, Medium, Dim.
- Each shortcut press shows a small translucent on-screen popup with the slot name or brightness level.
- The daemon plays short lighting cues for the battery: a green sweep when the charger is plugged in, amber and red pulses at 20 %, 10 % and 5 %.
- Zone animations also appear in the Profiles list, so they can be played with one click.

See [docs/SHORTCUT_SLOTS_AND_ZONE_STUDIO.md](docs/SHORTCUT_SLOTS_AND_ZONE_STUDIO.md) for details.

## Usage
### Command Line Interface
```sh
# Getting help
legion-kb-rgb --help

# Setting red color
legion-kb-rgb set -e Static -c 255,0,0,255,0,0,255,0,0,255,0,0

# Smooth Wave to the left
legion-kb-rgb set -e SmoothWave -s 4 -b 2 -d Left
```

## Compatibility
Tested on:
- Legion 5 (Pro) 2020-2024
- Ideapad Gaming 3 2021-2024
- LOQ 2023-2025
- LOQ 15IRX9

**Note:** Legion 7(i) and all models with white-only backlights are currently not supported.

## Building from Source
Requires Rust and Git.

1. Install dependencies:
   
   For Fedora Workstation, see the [Fedora installation guide](docs/Fedora-Guide.md).

2. Clone the repository:
   ```sh
   git clone https://github.com/KnightroParth/legion-keyboard-custom.git
   ```

3. Build using cargo:
   ```sh
   cargo build --release
   ```
