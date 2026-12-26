#!/usr/bin/env python3
"""Versión de DOCFiles. La única fuente es `version` en Cargo.toml.

    python3 scripts/version.py actual          → 0.16.0
    python3 scripts/version.py subir parche    → 0.16.1 (menor → 0.17.0, mayor → 1.0.0)
    python3 scripts/version.py notas 0.16.1    → sus notas en CHANGELOG.md o, si no hay, los commits desde la versión anterior

`subir` cambia Cargo.toml, Cargo.lock y README.md, vuelve a hacer docs/ayuda.html, y en CHANGELOG.md pasa «Sin publicar» a la versión nueva,
dejando otro vacío encima. Escribe `version=` y `tag=` para $GITHUB_OUTPUT.
"""
import datetime
import re
import subprocess
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
CARGO, LOCK, README, CHANGELOG = (RAIZ / f for f in ("Cargo.toml", "Cargo.lock", "README.md", "CHANGELOG.md"))
SEMVER = re.compile(r"(\d+)\.(\d+)\.(\d+)")
SIN_PUBLICAR = "## [Sin publicar]"


def leer(f):
    return f.read_text(encoding="utf-8")


def cambiar(f, patron, nuevo, veces=1):
    """Lo cambia y, si no está justo las veces que debe, se para."""
    t, n = re.subn(patron, nuevo, leer(f))
    if n != veces:
        sys.exit(f"{f.name}: la versión debería estar {veces} veces, y está {n}")
    f.write_text(t, encoding="utf-8", newline="\n")


def actual():
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', leer(CARGO))
    if not m or not SEMVER.fullmatch(m[1]):
        sys.exit("La versión de Cargo.toml no es válida")
    return m[1]


def siguiente(version, tipo):
    a, b, c = map(int, SEMVER.fullmatch(version).groups())
    s = {"mayor": (a + 1, 0, 0), "menor": (a, b + 1, 0), "parche": (a, b, c + 1)}.get(tipo) or sys.exit(f"Tipo desconocido: {tipo} (parche, menor o mayor)")
    return ".".join(map(str, s))


def subir(tipo):
    vieja = actual()
    nueva = siguiente(vieja, tipo)
    v = re.escape(vieja)
    cambiar(CARGO, rf'(?m)^version = "{v}"', f'version = "{nueva}"')
    # Los nuestros no llevan `source` detrás. Otra librería puede tener el mismo número.
    propios = len(list((RAIZ / "crates").glob("*/Cargo.toml")))
    cambiar(LOCK, rf'(name = "[^"]+"\nversion = )"{v}"(?!\nsource)', rf'\g<1>"{nueva}"', propios)
    cambiar(README, rf"(\*\*Estado:\*\* versión ){v}", rf"\g<1>{nueva}")
    t = leer(CHANGELOG)
    if t.count(SIN_PUBLICAR) != 1:
        sys.exit(f"CHANGELOG.md: tiene que haber un «{SIN_PUBLICAR}»")
    CHANGELOG.write_text(t.replace(SIN_PUBLICAR, f"{SIN_PUBLICAR}\n\n## [{nueva}] - {datetime.date.today().isoformat()}"), encoding="utf-8", newline="\n")
    subprocess.run([sys.executable, str(RAIZ / "herramientas/ayuda.py")], check=True, stdout=sys.stderr)
    print(f"version={nueva}\ntag=v{nueva}")


def notas(version):
    m = re.search(rf"(?ms)^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## \[|\Z)", leer(CHANGELOG))
    if m and m[1].strip():
        return m[1].strip()
    git = lambda *a: subprocess.run(["git", *a], cwd=RAIZ, capture_output=True, text=True, encoding="utf-8").stdout.strip()
    # La de esta versión puede estar ya puesta, o no.
    antes = next((t for t in git("tag", "--list", "v*", "--sort=-v:refname").split() if t != f"v{version}"), "")
    lista = git("log", "--format=- %s", f"{antes}..HEAD" if antes else "-20")
    return "### Cambios\n\n" + "\n".join(l for l in lista.splitlines() if l != f"- Versión {version}")


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["actual"]:
            print(actual())
        case ["subir", tipo]:
            subir(tipo)
        case ["notas", version]:
            print(notas(version))
        case _:
            sys.exit(__doc__)
