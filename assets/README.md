# Live molecular rendering

`molecular-atlas.gif` is the original 1104 × 258 design reference supplied for this project. It is kept for comparison and is **not embedded or played by the application**.

Rust calculates the 3D scene at the current timestamp and draws a 1104 × 258 RGB image, including antialiasing, a depth buffer, bright teal surface lighting, thin gold bonds, and contact pulses. The Kitty graphics transport sends zlib-compressed RGB pixels inside the card's plot area. Two alternating image IDs keep image memory bounded and are deleted on exit. Unsupported terminals use the same procedural geometry on a Braille grid.

The terminal draws the title, labels, caption, and rounded border as native text using the exact card component and palette used by the Claude, Codex, and GPU panels. The pixel image contains only the scene; it never scales or covers text or borders. When space is limited, the complete image is centered and reduced to fit instead of being cropped. Font changes and terminal zoom therefore apply consistently to all panels.

No Python, browser process, video decoder, prerecorded animation frames, or bundled bitmap font is needed at runtime.

Live rasterization and RGB transport use more CPU and SSH bandwidth than replaying pre-encoded frames. Rendering runs only while the scene is visible and targets 30 FPS; actual frame rate depends on the CPU, terminal, and connection.

The terminal acknowledges every image transfer. While a response is outstanding, the application skips image rendering/compression/transmission and continues handling usage updates and input. This bounds the graphics queue to one frame. Protocol responses are consumed separately from keyboard shortcuts, and partial responses expire so they cannot hold user input. The image commands and cleanup are buffered into a single write per frame.

Rotation coefficients are computed once per pose; protein positions and normals are transformed together in one allocation. The transport always displays the complete scene inside its fitted rectangle, with no scrolling or source-cropping state.
