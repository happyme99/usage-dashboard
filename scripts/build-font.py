"""Regenerate the small static font atlas; Pillow is needed only for this script."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

root = Path(__file__).resolve().parents[1]
font = ImageFont.truetype("DejaVuSansMono.ttf", 12)
atlas = bytearray()
for code in range(32, 128):
    image = Image.new("L", (8, 14))
    ImageDraw.Draw(image).text((0, -1), chr(code), font=font, fill=255)
    atlas.extend(image.tobytes())
assert len(atlas) == 96 * 8 * 14
(root / "assets/mono-8x14.bin").write_bytes(atlas)
