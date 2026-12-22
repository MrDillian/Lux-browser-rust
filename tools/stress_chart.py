"""Draw the paired resident and commit traces from summarize_stress.py using only the standard library."""
from pathlib import Path
import csv
from math import ceil
import sys

source = Path(sys.argv[1])
with source.open() as f:
    data = list(csv.DictReader(f))

# Data labels are fixed. Only parsed numeric values are placed in the SVG.
svg = ['''<svg xmlns="http://www.w3.org/2000/svg" width="1040" height="640" viewBox="0 0 1040 640">
<title>Lux private memory across five cycles of ten local tabs</title>
<desc>Each two-minute cycle opens ten local pages, closes them and waits one minute. Shaded intervals show the period with all ten pages open. Incomplete samples are excluded.</desc>
<style>text{font-family:Segoe UI,Arial,sans-serif;fill:#dce1f9;font-size:14px}.title{font-size:26px;font-weight:600}.small{fill:#abb4d1;font-size:13px}.axis{fill:#b4beda;text-anchor:end;font-size:12px}.section{font-size:17px;font-weight:600}</style>
<rect width="1040" height="640" rx="18" fill="#121522"/>
<text x="36" y="46" class="title">Lux  /  Ten-minute memory test</text>
<text x="36" y="72" class="small">Five two-minute cycles  ·  Shading marks ten open pages  ·  Each cycle ends with one minute at Home</text>
<path d="M715 39h28" stroke="#fbb467" stroke-width="3"/><text x="752" y="44">0.3 baseline</text>
<path d="M873 39h28" stroke="#73dfd0" stroke-width="3"/><text x="910" y="44">0.4 update</text>''']

def x_at(seconds):
    return 78 + seconds*1.52

for top, field, title, quantum in [(133,'residentMB','Private resident memory',100),
                                  (382,'privateMB','Private committed memory',200)]:
    height = 180
    svg.append(f'<text x="36" y="{top-19}" class="section">{title} (MiB)</text>')
    valid = [r for r in data if r['unreadableAcrossBoth']=='0' and r[field]]
    high = ceil(max(float(r[field]) for r in valid)/quantum)*quantum
    for cycle in range(5):
        svg.append(f'<rect x="{x_at(120*cycle+30)}" y="{top}" width="30.4" height="{height}" fill="#30374c"/>')
    for tick in range(0, high+1, quantum):
        y = top + height*(1-tick/high)
        svg.append(f'<path d="M78 {y}h912" stroke="#363c52"/><text x="67" y="{y+4}" class="axis">{tick}</text>')
    for t in range(0,601,60):
        x=x_at(t)
        svg.append(f'<text x="{x}" y="{top+height+21}" text-anchor="middle" class="small">{t//60}:00</text>')
    for build,color in [('before','#fbb467'),('after','#73dfd0')]:
        path=[]
        prev=-10
        for row in valid:
            if row['build'] != build:
                continue
            t=float(row['seconds'])
            y=top+height*(1-float(row[field])/high)
            x=x_at(t)
            path.append(f'{"L" if t-prev<7 else "M"}{x:.2f} {y:.2f}')
            if t%120>=105:
                svg.append(f'<circle cx="{x:.2f}" cy="{y:.2f}" r="2.8" fill="{color}"/>')
            prev=t
        svg.append(f'<path d="{" ".join(path)}" fill="none" stroke="{color}" stroke-width="2.7" stroke-linejoin="round" stroke-linecap="round"/>')
svg.append('''<text class="small" x="36" y="618">Dots show the final 15 seconds of each cycle. Gaps mark incomplete measurements during process shutdown.</text></svg>''')
source.with_suffix('.svg').write_text('\n'.join(svg),encoding='utf-8')
