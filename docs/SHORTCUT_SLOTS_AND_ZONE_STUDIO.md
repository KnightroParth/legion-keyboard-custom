# Shortcut Slots and Zone Animation Studio

Tested on: Lenovo IdeaPad Gaming 3 15ARH7 (82SB), ITE 048d:c973, Ubuntu 24.04, GNOME on X11

## Hardware findings (why there is no text or per-key drawing)

- Lenovo PSREF lists this model's backlight options as **4-Zone RGB**, blue or white. No per-key option.
- The only documented lighting command is HID feature report `0xCC 0x16`: effect, speed, brightness (1–2)
  and 12 colour bytes = 4 zones × RGB. Same protocol as OpenRGB's Lenovo 4-zone driver and upstream
  L5P-Keyboard-RGB, which lists `c973` as an IdeaPad 4-zone model and explicitly does not support per-key
  Legion 7 keyboards.
- The descriptor also declares reports `0x5A` (16 B) and `0x07` (191 B). Their purpose is undocumented;
  nothing was written to them.

Consequence: a frame can only contain four colours. Letters, scrolling text and pixel drawings cannot be
displayed on this keyboard, so they were not built. The Zone Animation Studio is the honest equivalent.

## Fn + Space

Physical captures (root evdev on every input node, hidraw on both ITE keyboards, XI2 raw events, and a
settings-file watch) showed Fn + Space sends only an empty HID report (`01 00 …`) on the ITE 8176 typing
keyboard, identical to pressing Fn alone. No key code reaches Linux; the keyboard firmware handles the
combination itself. The earlier `xdotool key 236` tests passed only because they injected a key the
hardware never sends.

The slot cycle is therefore driven by **Super + Space**. The listener reads global X11 key state every
30 ms with `XQueryKeymap` (no key grab, no input-device permissions, works with the window hidden). It
also still reacts to `XF86KbdLightOnOff`, in case firmware ever reports that key.

GNOME binds `<Super>space` to `switch-input-source`. With a single input source (`us`) that binding has
no visible effect, so it was left unchanged.

## Background service (works with the app closed)

`legion-kb-rgb daemon` runs without a window. It restores the saved lighting at login, plays
software effects and zone animations, and handles Super + Space. Only one process can drive the
keyboard, so the daemon and the app take turns:

- When the app opens, it asks the daemon to hand over the keyboard (it takes about 1 s).
- When the app quits or crashes, the daemon takes the keyboard back within ~2 s and restores
  whatever state the app left (profile, zone animation or Off).

Install it as a systemd user service so it starts at every login and restarts if it fails:

```ini
# ~/.config/systemd/user/legion-kb-rgb.service
[Unit]
Description=Legion RGB keyboard service (restores lighting, Super+Space slot cycle)
PartOf=graphical-session.target
After=graphical-session.target

[Service]
Environment=LEGION_KEYBOARD_CONFIG=%h/.config/legion-keyboard-control/settings.json
ExecStart=/path/to/legion-kb-rgb daemon
Restart=always
RestartSec=3

[Install]
WantedBy=graphical-session.target
```

```sh
systemctl --user daemon-reload
systemctl --user enable --now legion-kb-rgb.service
journalctl --user -u legion-kb-rgb -f   # log
```

Do not also autostart the app with `--gui --hideWindow`; the daemon replaces that.
Before login (at the login screen) no user service runs, so the keyboard shows its firmware default.

## Shortcut Slots tab

![Shortcut Slots tab](screenshots/shortcut-slots.png)

Four slots, then Off, then slot 1 again. Each slot is one of:

- **Saved profile** – any profile from the Effects & Profiles tab (built-in or software effects).
- **Zone animation** – any animation saved in the studio.
- **Empty** – skipped by the cycle.

Slots reference items by name; editing a slot never changes or deletes the item. A slot whose item was
deleted shows "missing" and is skipped. **Apply** plays a slot now; **Edit** opens the profile in the
Effects tab (with a *Save changes* banner) or the animation in the studio. **Save slots** persists.

## Zone Animation Studio tab

![Zone Animation Studio tab](screenshots/zone-animation-studio.png)

- Keyboard drawing of the 15ARH7 layout; every key shows its zone's colour. Zone boundaries are
  approximate (left / centre-left / centre-right / numpad). Click a key to select its zone; with
  **Paint mode** on, clicking fills the zone with the brush colour.
- Frames: add, duplicate, delete, reorder, per-frame duration (50 ms–10 s), optional fade to next frame.
- Undo / redo (100 steps), Loop, Brightness (Low/High = the hardware's two levels).
- Templates: Chase, Build-up, Pulse, Blank.
- **Preview** plays on screen only, **Save** stores in the library, **Apply to keyboard** plays on the
  hardware, **Assign to slot 1–4** saves and assigns.

Playback sleeps until the next colour change (≤ 50 ms slices so stop requests are prompt) and only writes
to the device when colours change; a held frame costs no HID traffic. Fades refresh at ~30 fps.

## Settings format (backward compatible)

New optional fields in `~/.config/legion-keyboard-control/settings.json`:

```json
"hotkey_slots": [
  {"kind": "Profile",   "name": "Cyberpunk Neon"},
  {"kind": "Animation", "name": "Circuit"},
  {"kind": "Empty"},
  {"kind": "Profile",   "name": "Ocean Flow"}
],
"zone_animations": [
  {"name": "Circuit", "looping": true, "brightness": "High",
   "frames": [{"zones": [[0,220,255],[0,0,0],[0,0,0],[0,0,0]], "duration_ms": 250, "fade": false}]}
],
"active_animation": "Circuit"
```

Files without `hotkey_slots` get the first four saved profiles as slots. Saves are atomic (temp file +
rename). If the file ever fails to parse, a copy is kept as `settings.json.unreadable-<timestamp>` before
defaults are used, instead of being silently overwritten.

## Source map

| File | Role |
|---|---|
| `app/src/hotkey_slots.rs` | Slot data type and cycle logic (pure, unit tested) |
| `app/src/manager/zone_animation.rs` | Animation data and timing sampler (pure, unit tested) |
| `app/src/manager/mod.rs` | `Message::ZoneAnimation` and the playback loop (HID via existing driver only) |
| `app/src/persist.rs` | Settings fields, migration, atomic save, unreadable-file backup |
| `app/src/gui/slot_manager.rs` | Shortcut Slots tab |
| `app/src/gui/zone_studio.rs` | Zone Animation Studio tab |
| `app/src/gui/keyboard_preview.rs` | Keyboard drawing and swatches |
| `app/src/gui/mod.rs` | Tabs, Super + Space listener, slot apply / cycle / restore |

The driver, HID backend (`linux-static-hidraw`), device filter and udev rule are unchanged.
