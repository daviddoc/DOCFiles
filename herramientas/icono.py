#!/usr/bin/env python3
"""Saca de `docfiles.svg` el .ico de Windows y el .png de la ventana en Linux. Necesita rsvg-convert y Pillow."""
import io, struct, subprocess
from pathlib import Path
from PIL import Image

D = Path(__file__).resolve().parent.parent / "crates/app-ui/iconos"
SVG = (D / "docfiles.svg").read_text()
TRAZO = 'd="M9.5 16.5a2.5 2.5 0 0 1 2.5-2.5h7l3 4h14a2.5 2.5 0 0 1 2.5 2.5V34a2.5 2.5 0 0 1-2.5 2.5H12A2.5 2.5 0 0 1 9.5 34z"'
# En los pequeños, el trazo mide un pixel justo y cae en medio de uno: si no, sale borroso.
JUSTO = {
    16: ("3", 'd="M10.5 13.5h7.5l3 3h16.5v18h-27z"'),
    24: ("2", 'd="M9 17a2 2 0 0 1 2-2h7l4 4h15a2 2 0 0 1 2 2V35a2 2 0 0 1-2 2H11a2 2 0 0 1-2-2z"'),
}


def png(n):
    s = SVG
    if n in JUSTO:
        ancho, trazo = JUSTO[n]
        assert TRAZO in s
        s = s.replace(TRAZO, trazo).replace('stroke-width="2"', f'stroke-width="{ancho}"')
    return subprocess.run(["rsvg-convert", "-w", str(n), "-h", str(n)], input=s.encode(), stdout=subprocess.PIPE, check=True).stdout


def bmp(b):
    im = Image.open(io.BytesIO(b)).convert("RGBA").transpose(Image.Transpose.FLIP_TOP_BOTTOM)
    n = im.width
    color, fila = im.tobytes("raw", "BGRA"), (n + 31) // 32 * 4
    mascara = bytearray(fila * n)
    for i, a in enumerate(im.getchannel("A").tobytes()):
        if a == 0:
            mascara[i // n * fila + i % n // 8] |= 0x80 >> i % n % 8
    return struct.pack("<IiiHHIIiiII", 40, n, 2 * n, 1, 32, 0, len(color) + len(mascara), 0, 0, 0, 0) + color + bytes(mascara)


todos = [(n, png(n)) for n in (16, 24, 32, 48, 64, 128, 256)]
# Los grandes, comprimidos: ocupan mucho menos y Windows los entiende.
datos = [(n, b if n > 64 else bmp(b)) for n, b in todos]
cabeza, sitio = struct.pack("<HHH", 0, 1, len(datos)), 6 + 16 * len(datos)
for n, b in datos:
    cabeza += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(b), sitio)
    sitio += len(b)
(D / "docfiles.ico").write_bytes(cabeza + b"".join(b for _, b in datos))
(D / "docfiles.png").write_bytes(todos[-1][1])
