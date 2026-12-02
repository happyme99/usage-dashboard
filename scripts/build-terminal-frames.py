from pathlib import Path
from PIL import Image
from io import BytesIO
import base64
root=Path(__file__).resolve().parents[1]
im=Image.open(root/'assets/molecular-atlas.gif')
rows=['ATLAS-PNG 1104 258'];duration=0
for i in range(im.n_frames):
 im.seek(i)
 rgb=im.convert('RGB');paletted=rgb.quantize(colors=256,dither=0)
 assert paletted.convert('RGB').tobytes()==rgb.tobytes(), 'quantization changed reference pixels'
 payload=BytesIO();paletted.save(payload,format='PNG',optimize=True)
 ms=im.info.get('duration',0);assert ms>0;duration+=ms
 rows.append(str(ms)+' '+base64.b64encode(payload.getvalue()).decode('ascii'))
assert im.n_frames==120 and duration==8000
out=root/'assets/molecular-atlas.frames';out.write_text('\n'.join(rows)+'\n')
print({'frames':im.n_frames,'duration_ms':duration,'packed_bytes':out.stat().st_size,'pixel_changes':0})
