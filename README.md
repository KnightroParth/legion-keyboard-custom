# Legion RGB Control

[![GitHub Stars](https://img.shields.io/github/stars/KnightroParth/legion-keyboard-custom?style=social)](https://github.com/KnightroParth/legion-keyboard-custom/stargazers)
[![GitHub Release](https://img.shields.io/github/v/release/KnightroParth/legion-keyboard-custom?include_prereleases)](https://github.com/KnightroParth/legion-keyboard-custom/releases)
[![Build Status](https://github.com/KnightroParth/legion-keyboard-custom/actions/workflows/release-rust.yml/badge.svg)](https://github.com/KnightroParth/legion-keyboard-custom/actions/workflows/release-rust.yml)
[![License: GPL-3.0](https://img.shields.io/github/license/KnightroParth/legion-keyboard-custom)](LICENSE)

Legion RGB Control is a cross-platform tool for controlling the 4-zone RGB backlight on Lenovo Legion, Lenovo LOQ, and IdeaPad Gaming laptops — featuring hardware effects, audio & screen-reactive lighting, custom presets, and WPM heatmaps.

## Download
Pre-built Windows & Linux binaries are available on the [Releases tab](https://github.com/KnightroParth/legion-keyboard-custom/releases).
Based on 4JX's [L5P-Keyboard-RGB](https://github.com/4JX/L5P-Keyboard-RGB).

## Available Effects
- **Static**: Selected colors stay constant.
- **Breath**: Pulses with selected colors.
- **Smooth**: Smooth transitions between colors.
- **Wave (Left/Right)**: Smooth rainbow wave effect.
- **AmbientLight**: Reacts to screen content (60 FPS, 100% saturation).
- **SmoothWave**: Smooth wave implementation.
- **Swipe**: Transitions colors from side to side.
- **Ripple**: Interactive key-press ripple effect.
- **Frequency Visualizer**: FFT frequency-band audio visualizer.
- **WPM Heat Map**: Displays typing speed.
- **Ocean Wave / Meteor**: Environmental effects.
- **Pomodoro**: Productivity timer.

> Looking for **Lightning**, **Fire**, **Audio Visualizer**, or **System Monitor**? Downloadable JSON presets (`lightning.json`, `fire.json`) and archived modules are available in [`custom-effects/`](custom-effects/) — open the `.json` files directly in the app via **Effect → Open**.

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
- LOQ 2023-2025 (including LOQ 15IRH8 / 16IRH8 & 15IRX9)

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

**Linux users:** Remember to configure udev rules so you can run without `sudo` — see [Keyboard Permissions (udev Rules)](docs/Fedora-Guide.md#keyboard-permissions-udev-rules).

## Support & Contributing
- **Enjoying the app?** Please consider leaving a ⭐ **[Star on GitHub](https://github.com/KnightroParth/legion-keyboard-custom)** to help more Lenovo laptop owners discover it!
- **Laptop model not detected?** Open a [Keyboard Support issue](https://github.com/KnightroParth/legion-keyboard-custom/issues/new?template=unsupported_keyboard.yml) with your hardware IDs so we can add support.
- **Want to contribute?** Check out [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## Disclaimer
> [!WARNING]
> **Use at your own risk.**
>
> This software is an unofficial, community-maintained project and is **not affiliated with, endorsed by, or supported by Lenovo**. It communicates directly with keyboard hardware over USB HID using reverse-engineered commands.
>
> This program is provided **"as is"**, without warranty of any kind, express or implied (see [LICENSE](LICENSE)). By downloading, building, or running this software, you acknowledge that **you do so at your own risk**, and that the authors, maintainers, and contributors are **not responsible or liable for any hardware damage, data loss, firmware issues, warranty voiding, or other damages** arising from its use.
