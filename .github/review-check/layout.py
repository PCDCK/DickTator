"""Import and translation timings for the portable Windows build. Hosted VM only."""
from pathlib import Path
import array, ctypes as C, json, math, os, subprocess, sys, time, wave
from ctypes import wintypes as W

if not (os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT")=="github-hosted"
        and os.getenv("GITHUB_REPOSITORY")=="PCDCK/DickTator"
        and os.getenv("GITHUB_ACTOR")=="PCDCK"
        and os.getenv("GITHUB_REF")=="refs/heads/qa/studio-ui-0.5"):
    raise RuntimeError("Only for the disposable hosted runner")
import random,struct,zlib
sys.stdout.reconfigure(encoding='utf-8',line_buffering=True)
user=C.WinDLL("user32",use_last_error=True)
Enum=C.WINFUNCTYPE(W.BOOL,W.HWND,W.LPARAM)
def func(name,result,*args):
    f=getattr(user,name)
    f.argtypes=args
    f.restype=result
    return f
enum=func('EnumWindows',W.BOOL,Enum,W.LPARAM)
child=func('GetDlgItem',W.HWND,W.HWND,C.c_int)
visible=func('IsWindowVisible',W.BOOL,W.HWND)
enabled=func('IsWindowEnabled',W.BOOL,W.HWND)
owner=func('GetWindowThreadProcessId',W.DWORD,W.HWND,C.POINTER(W.DWORD))
send=func('SendMessageTimeoutW',C.c_ssize_t,W.HWND,W.UINT,W.WPARAM,W.LPARAM,W.UINT,W.UINT,C.POINTER(C.c_ssize_t))
players=[]
ended=set()
app=None
main=None
def owned(h):
    ident=W.DWORD()
    return bool(h and owner(h,C.byref(ident)) and ident.value==app.pid)
def find():
    known=[]
    @Enum
    def visit(h,l):
        if owned(h) and visible(h) and child(h,410):known.append(h)
        return True
    enum(visit,0)
    return next(iter(known),None)
def wait(fn,label,limit=25):
    deadline=time.monotonic()+limit
    while time.monotonic()<deadline:
        assert app is None or app.poll() is None,"app closed"
        assert all(p.pid in ended or p.poll() is None for p in players),"player exited"
        result=fn()
        if result:return result
        time.sleep(.012)
    if main:print("UI timeout",read(413),read(414),read(416),read(456))
    raise TimeoutError(label)
def control(i):
    h=child(main,i) if i else main
    assert owned(h),i
    return h
def message(i,m,w=0,l=0):
    r=C.c_ssize_t()
    if not send(control(i),m,w,l,2,6000,C.byref(r)):raise RuntimeError((i,m,C.get_last_error()))
    return r.value
def read(i):
    buf=C.create_unicode_buffer(4096)
    message(i,13,len(buf),C.addressof(buf))
    return buf.value
def ready(i):return visible(control(i)) and enabled(control(i))
def click(i):
    wait(lambda:ready(i),f"button {i}")
    message(i,245)
def choose(i,index):
    assert ready(i)
    assert message(i,0x14e,index)==index
    message(0,0x111,i|(1<<16),control(i))

import re, statistics, shutil
base=Path(os.environ['RUNNER_TEMP'])/'two-signals'
labels=['old','dist','dist','old']
data=[]
n=12
for run,version in enumerate(labels):
    exe=Path(version,'preview','DickTator.exe').resolve()
    assert exe.is_file()
    durations=[]
    latencies=[]
    main=None
    try:
        for i in range(n):
            wav=base/f'series-{run}-{i:02}.wav'
            shutil.copyfile(base/f'speech-{i%2}.wav',wav)
            with wave.open(str(wav),'rb') as w: durations.append(w.getnframes()/w.getframerate())
            start=time.perf_counter()
            if i==0:
                app=subprocess.Popen([str(exe),str(wav)])
                main=wait(find,"app")
            else:
                subprocess.run([str(exe),str(wav)],timeout=18,check=True)
            wait(lambda:wav.name in read(460) and ready(464) and read(464)=="Распознать","file")
            if message(439,240)!=1:click(439)
            click(463)
            assert message(463,240)==1 and message(439,240)==1
            if i==0:print(version,run,"Startup to ready including first file",round(time.perf_counter()-start,3))
            t0=time.perf_counter()
            click(464)
            wait(lambda:ready(464) and read(464)=="Распознать" and ready(452) and "00:00" in read(455),"import+translation",limit=65)
            t1=time.perf_counter()
            text=read(455).lower()
            assert re.search('[а-яё]',text) and ('weather','london')[i%2] in text,(i,len(text),read(456))
            latencies.append(t1-t0)
            print(version,run,i,"ms",round(1000*(t1-t0)))
            click(454)
        click(117)
        assert app.wait(timeout=15)==0
    finally:
        if app is not None and app.poll() is None:app.terminate();app.wait(timeout=10)
    print('Result',version,run,'N',len(durations),'audio',round(sum(durations),3),'sum',round(sum(latencies),3),'first',round(latencies[0],3),'warm median',round(statistics.median(latencies[1:]),3))
    data.append(latencies)
for label in ('old','dist'):
    group=[row for k,row in zip(labels,data) if k==label]
    print('Average',label,'batch from click to result',round(statistics.mean(map(sum,group)),3),'warm median',round(statistics.median([x for row in group for x in row[1:]]),3))
print('Speed ratio',round((sum(data[0])+sum(data[3]))/(sum(data[1])+sum(data[2])),3))
