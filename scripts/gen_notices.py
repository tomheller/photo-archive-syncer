#!/usr/bin/env python3
"""Generates static/THIRD-PARTY-NOTICES.txt: the licenses of everything that ships inside the app. Settings shows it.
Run after adding or updating a dependency, a bundled model or bundled data (needs `npm ci` first):
    python3 scripts/gen_notices.py
"""
import json, pathlib, re, subprocess
root = pathlib.Path(__file__).resolve().parent.parent
TARGETS = ['x86_64-unknown-linux-gnu', 'aarch64-apple-darwin', 'x86_64-apple-darwin']
MANIFEST = ['--locked', '--manifest-path', str(root / 'src-tauri' / 'Cargo.toml')]
# npm packages whose code the build puts into the app, besides the "dependencies" in package.json.
NPM_BUNDLED = ['@sveltejs/kit', 'clsx', 'devalue', 'esm-env', 'svelte']
LICENSE_FILE = re.compile(r'^(un)?licen[sc]e|^copying|^copyright|^notice', re.I)

MIT = '''MIT License

Copyright (c) {who}

''' + (root / 'LICENSE').read_text().split('\n\n', 2)[2].strip()
ISC = '''Copyright 2013-2019 Michael Bostock

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.'''
BSD3 = '''Copyright (c) {who}

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this
   list of conditions and the following disclaimer in the documentation and/or
   other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may
   be used to endorse or promote products derived from this software without
   specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.'''


def cargo(*args):
    return subprocess.run(['cargo', *args], check=True, stdout=subprocess.PIPE, text=True, cwd=root).stdout


def shipped_crates():
    names = set()
    for t in TARGETS:
        for line in cargo('tree', *MANIFEST, '-e', 'normal', '--target', t, '--prefix', 'none', '-f', '{p}').splitlines():
            if line.strip():
                n, v = line.split()[:2]
                names.add((n, v.removeprefix('v')))
    pkgs = json.loads(cargo('metadata', *MANIFEST, '--format-version', '1'))['packages']
    return sorted((p for p in pkgs if p['source'] and (p['name'], p['version']) in names), key=lambda p: (p['name'], p['version']))


def license_texts(folder, expr):
    """The license files in a package. Where it offers a choice that includes MIT, only the MIT text (and any notice)."""
    files = sorted(f for f in pathlib.Path(folder).iterdir() if f.is_file() and LICENSE_FILE.match(f.name) and f.suffix != '.spdx')
    if re.search(r'\bMIT\b(?!-)', expr) and re.search(r' OR |/', expr) and 'AND' not in expr:
        mit = [f for f in files if 'mit' in f.name.lower()]
        if mit:
            files = mit + [f for f in files if re.match(r'notice|copyright', f.name, re.I)]
    return [t for t in (f.read_text(errors='replace').strip() for f in files) if t]


texts = {}  # normalised text -> (text, [who uses it])
def add(who, text):
    text = '\n'.join(l.rstrip() for l in text.replace('\r\n', '\n').replace('\f', '').split('\n')).strip('\n')
    texts.setdefault(' '.join(text.split()), (text, []))[1].append(who)


listing = []
for p in shipped_crates():
    who, expr = f"{p['name']} {p['version']}", p['license'] or ''
    listing.append(f"{who} | {expr} | {p['repository'] or 'https://crates.io/crates/' + p['name']}")
    found = license_texts(pathlib.Path(p['manifest_path']).parent, expr)
    if not found:  # The package names its license but ships no text.
        authors = ', '.join(re.sub(r'\s*<[^>]*>', '', a) for a in p['authors']) or f"the {p['name']} authors"
        if re.search(r'\bMIT\b(?!-)', expr): found = [MIT.format(who=authors)]
        elif expr == 'BSD-3-Clause': found = [BSD3.format(who=authors)]
        elif expr == 'MPL-2.0': found = ['MPL-2.0']
        else: raise SystemExit(f'{who} ({expr}) ships no license text: add one here')
    for t in found: add(who, t)

for name in sorted(set(NPM_BUNDLED) | set(json.loads((root / 'package.json').read_text())['dependencies'])):
    folder = root / 'node_modules' / name
    p = json.loads((folder / 'package.json').read_text())
    who, expr = f"{name} {p['version']}", p['license']
    repo = p.get('repository') or ''
    repo = repo.get('url', '') if isinstance(repo, dict) else repo
    listing.append(f"{who} | {expr} | {re.sub(r'^git[+]|[.]git$', '', repo) or 'https://www.npmjs.com/package/' + name}")
    found = license_texts(folder, expr)
    if not found and name.startswith('@tauri-apps/'): found = license_texts(root / 'node_modules/@tauri-apps/api', expr)
    if not found: raise SystemExit(f'{who} ({expr}) ships no license text: add one here')
    for t in found: add(who, t)

# An MPL package without a file uses the text another one ships.
if 'MPL-2.0' in texts:
    _, users = texts.pop('MPL-2.0')
    full = next(k for k in texts if k.startswith('Mozilla Public License Version 2.0'))
    texts[full][1].extend(users)

add('Rust standard library', MIT.format(who='The Rust Project Developers'))
models = root / 'src-tauri' / 'models'
add('YuNet face detection model', (models / 'yunet-LICENSE.txt').read_text())
add('SFace face recognition model', (models / 'sface-LICENSE.txt').read_text())
add('world-atlas (country outlines)', ISC)

rule = '=' * 80
out = [f'''Photo Archive Syncer: licenses

Photo Archive Syncer itself is under the MIT license:

{(root / 'LICENSE').read_text().strip()}

It contains the work of others, listed here with their licenses. Where a component
offers a choice of licenses that includes MIT, it is used under MIT.

{rule}
Models and data

YuNet face detection model | MIT | https://github.com/opencv/opencv_zoo
SFace face recognition model | Apache-2.0 | https://github.com/opencv/opencv_zoo
Place names | from GeoNames (https://www.geonames.org), CC BY 4.0
  (https://creativecommons.org/licenses/by/4.0/), as packaged by reverse_geocoder
Country outlines | Natural Earth, public domain; packaged by world-atlas, ISC |
  https://github.com/topojson/world-atlas
SQLite | public domain | https://www.sqlite.org

{rule}
Software

The source code of each component, including those under the Mozilla Public License
2.0, is available at the address next to it. None of them was changed.

Rust standard library | MIT OR Apache-2.0 | https://github.com/rust-lang/rust
''' + '\n'.join(listing), '''The AppImage also carries system libraries from Ubuntu 22.04, such as GTK and
WebKitGTK (LGPL). Their licenses and source code are available from Ubuntu:
https://packages.ubuntu.com/jammy/''']
for text, users in sorted(texts.values(), key=lambda t: t[1][0].lower()):
    out.append(f"{rule}\nLicense of: {', '.join(users)}\n\n{text}")
(root / 'static' / 'THIRD-PARTY-NOTICES.txt').write_text('\n\n'.join(out) + '\n')
print(len(listing), 'packages,', len(texts), 'license texts')
