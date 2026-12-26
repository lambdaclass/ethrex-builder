"""Which swaps from `reroute_bound.py` had another V2 or V3 pool to go to, as of now.

`python3 tools/reroute_pools.py <adverse.json>`. Needs pycryptodome.
"""
import json,sys,urllib.request,time
from collections import defaultdict
from Crypto.Hash import keccak
URL="https://ethereum-rpc.publicnode.com"
ERR=[]
def many(calls,n=50):
    out=[]
    for i in range(0,len(calls),n):
        body=json.dumps([dict(jsonrpc="2.0",id=j,method="eth_call",params=[dict(to=a,data=d),B]) for j,(a,d,B) in enumerate(calls[i:i+n])]).encode()
        for wait in(3,6,12,24,48):
            try:
                r=json.load(urllib.request.urlopen(urllib.request.Request(URL,body,{"content-type":"application/json","user-agent":"curl/8"}),timeout=30))
                assert isinstance(r,list); break
            except Exception as e: print('retry',str(e)[:80],flush=True); time.sleep(wait)
        else: raise SystemExit('rpc')
        bad=[x for x in r if 'result' not in x]; ERR.extend(str(x.get('error'))[:90] for x in bad); out+=[x.get('result') or '0x' for x in sorted(r,key=lambda x:x['id'])]; time.sleep(1.5)
    return out
sel=lambda s:'0x'+keccak.new(digest_bits=256,data=s.encode()).hexdigest()[:8]
pad=lambda a:a[2:].rjust(64,'0'); h=lambda n:'%064x'%n
W="0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2";Q={W:1566/1e18,"0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48":1e-6,"0xdac17f958d2ee523a2206206994597c13d831ec7":1e-6}
rows=json.load(open(sys.argv[1])); calls=[];meta=[]
for n,r in enumerate(rows):
    B="latest"
    for x in {r[7],r[8]}-set(Q)-{'eth'}:
        for q in Q:
            for F in("0x5c69bee701ef814a2b6a3edd4b1652cb9cc5aa6f","0xc0aee478e3658e2610c5f7a4a2e1777ce9e4f2ac"): calls.append((F,sel('getPair(address,address)')+pad(x)+pad(q),B));meta.append((n,q))
            for fee in(100,500,3000,10000): calls.append(("0x1f98431c8ad98523631ae4a59f267346ea31f984",sel('getPool(address,address,uint24)')+pad(x)+pad(q)+h(fee),B));meta.append((n,q))
print(len(rows),'swaps',len(calls),'calls',flush=True)
found=[(n,q,'0x'+a[-40:]) for (n,q),a in zip(meta,many(calls)) if len(a)>=66 and int(a,16)]
bal=many([(q,sel('balanceOf(address)')+pad(p),"latest") for n,q,p in found])
alt=defaultdict(list)
for (n,q,p),v in zip(found,bal): alt[n].append((p,int(v,16)*Q[q] if len(v)>=66 else 0))
tot=0;k=0
for lim in(1,5,20):
    ok=[r for n,r in enumerate(rows) if any(p not in r[9] and usd>=lim*r[3] for p,usd in alt[n])]
    print(f'another V2/V3 pool holding {lim}x the trade: {len(ok)} swaps, bound ${sum(r[1] for r in ok):.2f}')
v4=[r for r in rows if any(len(p)==66 for p in r[9])]; print('used a V4 pool',len(v4),'bound $%.2f'%sum(r[1] for r in v4))
from collections import Counter; print('errors',Counter(ERR).most_common(5))
