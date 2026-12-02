# Terminal pixel animation

`molecular-atlas.gif` is the 1104 × 258 reference animation supplied for this project: 120 frames over eight seconds.

`molecular-atlas.frames` stores the same fully composited frames as lossless, base64-encoded PNGs, preceded by their durations in milliseconds. Its first line identifies the format and source dimensions. The runtime streams these pre-encoded frames through the Kitty graphics protocol. It needs no Python, browser process, image decoder, or additional Rust dependency.

To regenerate the frame pack with Python and Pillow installed:

```sh
python3 scripts/build-terminal-frames.py
```

The generator asserts that conversion changed no RGB pixels and preserves the original frame timings. The terminal uses two alternating image IDs, deleting the previous image after replacement and both on exit, so the client does not retain an entire decoded animation.
