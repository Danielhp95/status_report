#!/usr/bin/env python3
"""ansi2html.py out.html title1 file1.ansi [title2 file2.ansi ...]: panes side by side."""
import html, re, sys
SGR = re.compile(r'\x1b\[([0-9;:]*)m')
BASE = ['#1c1b19','#e05252','#7aa88a','#c8b468','#6a8fb0','#b07aa8','#7aa8a8','#d8d0c0']
def c256(n):
    if n < 8: return BASE[n]
    if n < 16: return BASE[n-8]
    if n < 232:
        n -= 16; r, g, b = n//36, (n//6)%6, n%6
        f = lambda x: 0 if x == 0 else 55 + 40*x
        return '#%02x%02x%02x' % (f(r), f(g), f(b))
    v = 8 + 10*(n-232); return '#%02x%02x%02x' % (v, v, v)
def convert(text):
    plain = [re.sub(r'\x1b\[[0-9;:]*m', '', l) for l in text.split('\n')]
    width = max((len(l) for l in plain if '\t' not in l), default=80)
    out = []
    st = {}
    for line in text.split('\n'):
        # expand tabs to 8-column stops, counting visible columns only
        col = 0; res = []; k = 0
        while k < len(line):
            m = SGR.match(line, k)
            if m: res.append(m.group(0)); k = m.end(); continue
            ch = line[k]
            if ch == '\t':
                n = max(min(8 - col % 8, width - 1 - col), 0); res.append(' ' * n); col += n
            else:
                res.append(ch); col += 1
            k += 1
        line = ''.join(res)
        pos = 0; buf = []
        def span(s):
            if not s: return
            fg, bg = st.get('fg', '#d8d0c0'), st.get('bg')
            if st.get('rev'): fg, bg = (bg or '#1c1b19'), fg
            css = f'color:{fg};' + (f'background:{bg};' if bg else '')
            if st.get('b'): css += 'font-weight:bold;'
            if st.get('i'): css += 'font-style:italic;'
            if st.get('d'): css += 'opacity:.6;'
            buf.append(f'<span style="{css}">{html.escape(s)}</span>')
        for m in SGR.finditer(line):
            span(line[pos:m.start()].replace('\t', '    ')); pos = m.end()
            ps = [p for p in re.split('[;:]', m.group(1))] or ['0']
            i = 0
            while i < len(ps):
                p = int(ps[i] or 0)
                if p == 0: st.clear()
                elif p == 1: st['b'] = 1
                elif p == 2: st['d'] = 1
                elif p == 3: st['i'] = 1
                elif p == 7: st['rev'] = 1
                elif p == 22: st.pop('b', None); st.pop('d', None)
                elif p == 23: st.pop('i', None)
                elif p == 27: st.pop('rev', None)
                elif p in (38, 48):
                    key = 'fg' if p == 38 else 'bg'
                    if ps[i+1] == '2': st[key] = '#%02x%02x%02x' % tuple(int(x) for x in ps[i+2:i+5]); i += 4
                    else: st[key] = c256(int(ps[i+2])); i += 2
                elif p == 39: st.pop('fg', None)
                elif p == 49: st.pop('bg', None)
                elif 30 <= p <= 37: st['fg'] = BASE[p-30]
                elif 40 <= p <= 47: st['bg'] = BASE[p-40]
                elif 90 <= p <= 97: st['fg'] = BASE[p-90]
                i += 1
        span(line[pos:].replace('\t', '    '))
        out.append(''.join(buf))
    return '\n'.join(out)
out = sys.argv[1]; args = sys.argv[2:]
cols = ''.join(f'<div class="p"><div class="t">{html.escape(t)}</div><pre>{convert(open(f).read())}</pre></div>' for t, f in zip(args[::2], args[1::2]))
open(out, 'w').write(f'''<!doctype html><meta charset="utf-8"><style>
body{{background:#151412;margin:0;padding:18px;display:flex;gap:18px;font-family:"JetBrainsMono Nerd Font","JetBrains Mono","DejaVu Sans Mono",monospace}}
.p{{background:#1c1b19;border:1px solid #333;border-radius:8px;padding:10px 12px}}
.t{{color:#9a9288;font:13px sans-serif;margin-bottom:8px}}
pre{{margin:0;font-size:13px;line-height:1.25;color:#d8d0c0;font-family:inherit}}</style>{cols}''')
