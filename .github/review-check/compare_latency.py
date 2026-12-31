"""Compare decoder timings without storing or printing transcripts."""
import csv,sys,math
from collections import defaultdict,Counter
from pathlib import Path

def check(value):
    if not value: raise RuntimeError("Invalid paired data")
def pct(x,k):
    return sorted(x)[math.ceil(k*len(x)/100)-1]

def run():
    a,b=[Path(k+".events.txt").read_bytes() for k in ("old","new")]
    check(a==b)
    rows=a.splitlines()
    check(len(rows)==52 and all(len(r.split(b'\t'))==3 for r in rows))
    print("Verified matching event, text and word-time digests on",len(rows),"recognizer sessions")
    fingerprints={}
    results=defaultdict(list)
    counts=Counter()
    identities=defaultdict(set)
    for group in ('old','new'):
        for order in ['a','b']:
            path=Path(group+order+".raw.tsv")
            with path.open(encoding="utf-8-sig") as f:
                for r in csv.DictReader(f,delimiter='\t'):
                    key=(r['first'],r['last'],r['last_clip_ms'],r['tail_ms'])
                    tpl=(r["pcm_sha256"],r['frames'],r['last_frames'])
                    check(fingerprints.setdefault(key,tpl)==tpl)
                    check(r["preview"]=="p2")
                    mode="switch" if key[0]!=key[1] else r['mode']
                    counts[group,mode,key]+=1
                    identities[group,mode,key].add((r['chars'],r['final_lang']))
                    for length,pause in [('all','all'),(key[2],key[3])]:
                        results[group,mode,length,pause].append(r)
                    check(abs(sum(float(r[k]) for k in ["wait_ms","last_push_ms","finish_ms"])-float(r["release_ms"]))<.000004)
    check(len(counts)==108 and set(counts.values())=={4})
    print("version\tmode\tlength_ms\ttail_ms\tn\tmedian_ms\tp95_ms\tmax_ms\tmedian_finish\tp95_finish\tmedian_push_sum\tp95_wait\tlate\tempty\tmatched")
    for key,rr in results.items():
        vals=lambda kind:[float(r[kind]) for r in rr]
        latency=vals("release_ms")
        times=[pct(latency,50),pct(latency,95),max(latency),pct(vals('finish_ms'),50),pct(vals('finish_ms'),95),pct(vals('push_sum_ms'),50),pct(vals('wait_ms'),95)]
        print(*key,len(rr),*(f'{n:.3f}' for n in times),sum(n>=750 for n in latency),sum(int(r["chars"])==0 for r in rr),sum(r["last"]==r["final_lang"] for r in rr),sep='\t')
    changed=[(m,k) for g,m,k in identities if g=="old" and identities[g,m,k]!=identities["new",m,k]]
    print("Variable-clock char count or final language differences",len(changed),changed[:10])

if __name__=="__main__":run()
