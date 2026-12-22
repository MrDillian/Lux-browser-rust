"""Summarize a paired run. Example: python tools/summarize_stress.py target/stress-YYYYMMDD-HHMMSS"""
from collections import defaultdict
import csv
from datetime import datetime
import json
from pathlib import Path
from statistics import median
import sys

run = Path(sys.argv[1])
start = float((run / 'started.txt').read_text())
builds = {str(pid):name for name,pid in json.loads((run/'pids.json').read_text()).items()}
groups = defaultdict(list)
misses = {}
with (run/'ram.csv').open(encoding='utf-8-sig') as source:
    for row in csv.DictReader(source):
        sample = int(row['Sample'])
        if row['Scope']=='Total':
            misses[sample] = int(row['Unreadable'])
        if row['Scope']=='Process' and row['RootPID'] in builds:
            groups[sample,builds[row['RootPID']]].append(row)
points=[]
for (sample,build), rows in sorted(groups.items()):
    sec = datetime.fromisoformat(rows[0]['TimestampUtc'].replace('Z','+00:00')).timestamp()-start
    cycle = int(sec//120)+1
    phase = sec%120
    tag = 'opening' if phase<30 else 'loaded' if phase<50 else 'closing' if phase<60 else 'settling' if phase<105 else 'idle'
    def total(col, role=None):
        values=[r[col] for r in rows if not role or r['Role']==role]
        return round(sum(map(float,values)),3) if all(values) else None
    points.append(dict(sample=sample,seconds=round(sec,2),cycle=cycle,phase=tag,build=build,
        processes=len(rows),renderers=sum(r['Role']=='renderer' for r in rows),
        workingMB=total('WorkingSet64MB'),privateMB=total('PrivateMemorySize64MB'),
        residentMB=total('PrivateResidentMB'),hostMB=total('PrivateMemorySize64MB','host'),
        gpuMB=total('PrivateMemorySize64MB','gpu'),rendererMB=total('PrivateMemorySize64MB','renderer'),
        unreadableAcrossBoth=misses.get(sample,-1)))

with (run/'summary.csv').open('w',newline='') as dest:
    writer=csv.DictWriter(dest,fieldnames=points[0].keys())
    writer.writeheader()
    writer.writerows(points)
print('Sample pairs:',len(points)//2,'Total process read misses:',sum(misses.values()))
print('Cycle   phase     build  samples   PIDs  renderers  private   resident    host   gpu')
for cycle in sorted({p['cycle'] for p in points}):
    for phase in ('loaded','idle'):
        for build in ('before','after'):
            batch=[p for p in points if p['build']==build and p['cycle']==cycle and p['phase']==phase and p['unreadableAcrossBoth']==0]
            if not batch:
                continue
            def mid(field):
                vals=[p[field] for p in batch if p[field] is not None]
                return median(vals) if vals else float('nan')
            print(f"{cycle:5}   {phase:7} {build:7} {len(batch):7} {mid('processes'):6.0f} {mid('renderers'):10.0f} {mid('privateMB'):9.2f} {mid('residentMB'):10.2f} {mid('hostMB'):7.2f} {mid('gpuMB'):7.2f}")
for phase in ('loaded','idle'):
    for build in ('before','after'):
        batch=[p for p in points if p['build']==build and p['phase']==phase and not p['unreadableAcrossBoth']]
        if batch:
            print(phase,build, 'medians', {key:round(median(v),2) for key in ('processes','renderers','privateMB','residentMB','hostMB','gpuMB') if (v:=[p[key] for p in batch if p[key] is not None])})
