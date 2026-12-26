"""The most that a new route could win back for swaps whose pools moved against them in the block.

`python3 tools/reroute_bound.py <blocks directory> <adverse.json>`, from the root of the repository.
"""
import gzip,json,glob,sys
from collections import Counter
sys.setrecursionlimit(100000)
M=json.load(gzip.open('fixtures/reroute/market-26709026.json.gz')); A={t['name']:t['address'] for t in M['tokens']}
WETH=A['WETH']; USD={A['USDC']:1e6,A['USDT']:1e6,A['DAI']:1e18}; ETHP=1566.0; SIX=set(A.values())|{'eth'}
XF='0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef'
V3={'0xc42079f94a6350d7e6235f29174924f928cc2ac818eb64fed8004e115fbcca67','0x19b47279256b2a23a1665c810c8d55a1758940ee09377d4f8d26497a3577dc83'}
V4='0x40e9cecb9f5f1f1c5b9c97dec2917b7ee92e57ba5563708daca94dd84ad7112f'; SY='0x1c411e9a96e071241c2f21f7726b17ae89e3cab4c78be50e062b03a9fffbbad1'; V2='0xd78ad95fa46c994b6551d0da85fc275fe613ce37657fb8d5e3d130840159d822'
w=lambda d,i:int(d[2+64*i:66+64*i],16); s=lambda v:v-(1<<256) if v>>255 else v
def flows(c,who,d):
    if c.get('error'): return
    v=int(c.get('value','0x0'),16)
    if v and c['type'] in('CALL','CREATE','CREATE2','SELFDESTRUCT'):
        if c['from']==who:d['eth']-=v
        if c.get('to')==who:d['eth']+=v
    for l in c.get('logs',[]):
        if l['topics'] and l['topics'][0]==XF and len(l['topics'])==3 and len(l['data'])>=66:
            n=int(l['data'][:66],16)
            if l['topics'][1][26:]==who[2:]:d[l['address']]-=n
            if l['topics'][2][26:]==who[2:]:d[l['address']]+=n
    for x in c.get('calls',[]):flows(x,who,d)
def usd(t,n): return n/1e18*ETHP if t in('eth',WETH) else n/USD[t] if t in USD else None
C=Counter();V=Counter();rows=[]
price={}
for f in sorted(glob.glob(sys.argv[1]+'/*.gz')):
    b=json.load(gzip.open(f)); start={}   # pool -> price before its first change in this block
    for i,(tx,r,t) in enumerate(zip(b['block']['transactions'],b['receipts'],b['traces'])):
        used=[]   # (pool, direction, price before this swap)
        for l in r['logs']:
            if not l['topics']: continue
            k=l['topics'][0]; d=l['data']
            if k in V3 or k==V4:
                p=l['address'] if k in V3 else l['topics'][1]; a0=s(w(d,0)); a0=-a0 if k==V4 else a0
                old=price.get(p); used.append((p,a0>0,old)); price[p]=(w(d,2)/2**96)**2
            elif k==SY:
                p=l['address']; r0,r1=w(d,0),w(d,1); syn=(p,price.get(p)); price[p]=r1/r0 if r0 else None
            elif k==V2:
                p=l['address']; used.append((p,w(d,0)>0,syn[1] if syn[0]==p else None))
            else: continue
            start.setdefault(p,(used[-1][2] if k!=SY else syn[1]))
        if r['status']!='0x1': continue
        d=Counter(); flows(t['result'],r['from'],d); d={k:v for k,v in d.items() if v}
        ng=[k for k,v in d.items() if v<0]; ps=[k for k,v in d.items() if v>0]
        if len(ng)!=1 or len(ps)!=1 or {ng[0],ps[0]}=={'eth',WETH}: continue
        six=ng[0] in SIX and ps[0] in SIX; g='six' if six else 'other'
        size=usd(ng[0],-d[ng[0]]); size=size if size is not None else usd(ps[0],d[ps[0]])
        C[g]+=1
        if size is None: C[g+' no dollar side']+=1; continue
        V[g]+=size
        if not used: C[g+' no pool event']+=1; V[g+' no pool event']+=size; continue
        first={}
        for p,z,old in used: first.setdefault(p,(z,old))
        bad=0;moved=False
        for p,(z,old) in first.items():
            st=start.get(p)
            if old is None or st is None: 
                continue
            if old!=st: moved=True
            m=(old/st-1) if z else (st/old-1)   # selling token0 wants a high price
            bad+=max(0,-m)
        unk=all(o is None for _,o in first.values())
        if unk: C[g+' pool first seen']+=1; V[g+' pool first seen']+=size; continue
        C[g+(' moved' if moved else ' unmoved')]+=1; V[g+(' moved' if moved else ' unmoved')]+=size
        if bad>0: rows.append((g,bad*size,bad*1e4,size,int(b['block']['number'],16),i,len(first),ng[0],ps[0],list(first)))
for k in sorted(C): print(f'{k:28}{C[k]:6}  ${V[k]:,.0f}')
for g in('six','other'):
    x=sorted([r for r in rows if r[0]==g],key=lambda r:-r[1]); print(g,'swaps moved against',len(x),'bound $%.2f'%sum(r[1] for r in x),'without the top one $%.2f'%sum(r[1] for r in x[1:]))
    for r in x[:8]: print('  $%.2f  %.1f bps  size $%.0f  block %d pos %d pools %d'%r[1:7])
json.dump([r for r in rows if r[0]=='other'],open(sys.argv[2],'w'))
