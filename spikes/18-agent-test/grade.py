import math, random, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
exe = sys.argv[1]
fixed = {
 'behind the start':   [(0,-30)],
 'behind, then on':    [(0,-40),(40,-40),(40,20)],
 'hairpins':           [(0,60),(20,60),(20,0),(40,0),(40,60)],
 'reversal':           [(0,80),(0,20),(0,100)],
 'wide fast turns':    [(0,150),(100,250),(250,250),(300,100)],
 'slalom':             [(10,30),(-10,60),(10,90),(-10,120),(0,150)],
 'square, tight':      [(0,22),(22,22),(22,0),(0,0)],
 'one long straight':  [(0,400)],
}
def run(kind, pts):
    out = subprocess.run([exe, kind] + [f'{x:.2f},{z:.2f}' for x,z in pts], capture_output=True, text=True).stdout
    return out.splitlines()[0] if out else 'CRASH'
r = random.Random(20261230)
def course():
    pts=[(0.0,0.0)]; n=r.randint(3,8)
    while len(pts)<=n:
        a=r.uniform(0,2*math.pi); d=r.uniform(20,90); p=(pts[-1][0]+d*math.sin(a), pts[-1][1]+d*math.cos(a))
        pts.append(p)
    return pts[1:]
rand=[course() for _ in range(400)]
with ThreadPoolExecutor(8) as pool:
    for k in ('car','motorcycle','tank'):
        for name,pts in fixed.items():
            print(f'{name:20}', run(k,pts))
        res=list(pool.map(lambda c: run(k,c), rand))
        bad=[(c,l) for c,l in zip(rand,res) if ' PASS ' not in l]
        print(f'== {k}: {len(rand)-len(bad)} of {len(rand)} random courses passed')
        for c,l in bad[:4]: print('   ', l)
