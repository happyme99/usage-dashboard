# Live molecular rendering

`molecular-atlas.gif` is the original 1104 × 258 design reference supplied for this project. It is kept for comparison and is **not embedded or played by the application**.

Rust calculates the 3D scene at the current timestamp and draws a 1104 × 258 RGB image, including antialiasing, a depth buffer, surface lighting, thin bonds, and contact pulses. The Kitty graphics transport sends zlib-compressed RGB pixels. Two alternating image IDs keep image memory bounded and are deleted on exit. Unsupported terminals use the same procedural geometry on a Braille grid.

`mono-8x14.bin` is a static 96-glyph, 8 × 14 alpha atlas rendered from DejaVu Sans Mono 12px for the small instrument labels. Its license is in `font-LICENSE.txt`. To regenerate it with Python, Pillow, and the DejaVu fonts installed:

```sh
python3 scripts/build-font.py
```

No Python, browser process, video decoder, prerecorded animation frames, or installed system font is needed at runtime.

Live rasterization and RGB transport use more CPU and SSH bandwidth than replaying pre-encoded frames. Rendering runs only while the scene is visible and targets 30 FPS; actual frame rate depends on the CPU, terminal, and connection.
