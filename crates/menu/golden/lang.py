#!/usr/bin/env python3
"""Writes crates/menu/data/<ver>/en_us.txt: the client's en_us item and block names as
ClientLanguage loads them (Language.loadFromJson's format rewrite, then
DeprecatedTranslationsInfo.applyToMap: removed keys dropped, renamed keys moved).
  python3 -I crates/menu/golden/lang.py <ver>...   (reads ref/jars/<ver>-client.jar)"""
import json, re, sys, zipfile, pathlib

root = pathlib.Path(__file__).resolve().parents[3]
UNSUPPORTED = re.compile(r'%(\d+\$)?[\d.]*[df]')
for ver in sys.argv[1:]:
    with zipfile.ZipFile(root / 'ref' / 'jars' / f'{ver}-client.jar') as z:
        lang = json.loads(z.read('assets/minecraft/lang/en_us.json'))
        deprecated = json.loads(z.read('assets/minecraft/lang/deprecated.json'))
    m = {k: UNSUPPORTED.sub(lambda g: '%' + (g.group(1) or '') + 's', v) for k, v in lang.items()}
    for k in deprecated.get('removed', []):
        m.pop(k, None)
    for old, new in deprecated.get('renamed', {}).items():
        val = m.pop(old, None)
        if val is None:
            m.pop(new, None)
        else:
            m[new] = val
    out = root / 'crates' / 'menu' / 'data' / ver / 'en_us.txt'
    lines = [f"{k}\t{v.replace(chr(92), chr(92) * 2).replace(chr(10), chr(92) + 'n')}" for k, v in sorted(m.items()) if k.startswith(('item.', 'block.'))]
    out.write_text('\n'.join(lines) + '\n')
    print(ver, len(lines), 'names')
