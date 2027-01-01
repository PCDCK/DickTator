"""Windows launch and memory check for the portable Windows build. Hosted VM only."""
from pathlib import Path
import ctypes as C, json, os, statistics, subprocess, sys, time
from ctypes import wintypes as W

if not (os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT")=="github-hosted"
        and os.getenv("GITHUB_REPOSITORY")=="PCDCK/DickTator"
        and os.getenv("GITHUB_ACTOR")=="PCDCK"
        and os.getenv("GITHUB_REF")=="refs/heads/qa/studio-ui-0.5"):
    raise RuntimeError("Only for the disposable hosted runner")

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
def ready(i):return child(main,i) and visible(control(i)) and enabled(control(i))

clock=time.perf_counter
resources=func('GetGuiResources',W.DWORD,W.HANDLE,W.DWORD)
sibling=func("GetWindow",W.HWND,W.HWND,W.UINT)
redraw=func("RedrawWindow",W.BOOL,W.HWND,C.c_void_p,W.HANDLE,W.UINT)
iconic=func("IsIconic",W.BOOL,W.HWND)
kernel=C.WinDLL("kernel32",use_last_error=True)
ps=C.WinDLL("psapi",use_last_error=True)
class Counters(C.Structure):
    _fields_=[('cb',W.DWORD),('page_fault',W.DWORD)]+[
        (name,C.c_size_t) for name in "peak current pp p pn n page peakpage private".split()]
mem=ps.GetProcessMemoryInfo
mem.argtypes=[W.HANDLE,C.POINTER(Counters),W.DWORD]
mem.restype=W.BOOL
times=kernel.GetProcessTimes
times.argtypes=[W.HANDLE]+[C.POINTER(W.FILETIME)]*4
times.restype=W.BOOL
def usage():
    counter=Counters()
    counter.cb=C.sizeof(counter)
    process=int(app._handle)
    assert mem(process,C.byref(counter),counter.cb)
    return dict(working_MiB=round(counter.current/2**20,2),private_MiB=round(counter.private/2**20,2),
                peak_MiB=round(counter.peak/2**20,2),gdi=resources(process,0),user=resources(process,1))
def cpu():
    ts=[W.FILETIME() for i in range(4)]
    assert times(int(app._handle),*[C.byref(t) for t in ts])
    return sum((t.dwHighDateTime<<32)|t.dwLowDateTime for t in ts[2:])/1e4
def count():
    h=sibling(control(0),5)
    n=0
    while h:
        n+=1
        assert n<2048
        h=sibling(h,2)
    return n
def wait(check,name):
    deadline=clock()+16
    while clock()<deadline:
        assert app.poll() is None,'client exited'
        value=check()
        if value:return value
        time.sleep(.001)
    raise TimeoutError(name)
def flush():
    message(0,0)
    redraw(control(0),None,None,0x180)  # UPDATENOW|ALLCHILDREN
    message(0,0)
def ready_status():
    s=read(104)
    if not s or s.startswith("Подготовка"):return None
    assert not s.startswith("Ошибка"),s
    return s
def ms(start):
    return round(1000*(clock()-start),3)
def run(key,extended=False):
    global app,main
    name='old' if key=='A' else 'dist'
    exe=Path(name,'preview','DickTator.exe').resolve(strict=True)
    main=None
    t=clock()
    app=subprocess.Popen([str(exe)])
    try:
        main=wait(find,'main')
        flush()
        first=ms(t)
        status=wait(ready_status,'TinyASR ready')
        flush()
        result=dict(window_ms=first,ready_ms=ms(t),windows=count())
        if key=='B':
            assert ready(304) and ready(307) and not child(main,423)
        time.sleep(.6)
        result.update(usage())
        if extended:
            t=clock()
            begin=cpu()
            time.sleep(4)
            result['cpu_ms_per_s']=round((cpu()-begin)/(clock()-t),3)
        if key=='B':
            t=clock()
            message(304,245)
        wait(lambda:ready(423),"record ready")
        if key=='B':
            flush()
            result.update(studio_ms=ms(t),studio_children=count())
        time.sleep(.35)
        result.update({'record_'+k:v for k,v in usage().items()})
        message(0,0x10)
        wait(lambda:not visible(main) or iconic(main),"close to tray")
        time.sleep(.25)
        result.update({'tray_'+k:v for k,v in usage().items()})
        t=clock()
        begin=cpu()
        time.sleep(12)
        result['tray_cpu_ms_per_s']=round((cpu()-begin)/(clock()-t),3)
        result.update({'idle_'+k:v for k,v in usage().items()})
        t=clock()
        message(0,0x111,301)
        wait(lambda:visible(main) and not iconic(main),"restore")
        flush()
        result['restore_ms']=ms(t)
        if extended:
            print('status',key,status)
        if extended and key=='B':
            message(0,0x112,0xf020)
            wait(lambda:not visible(main) or iconic(main),"minimize to tray")
            message(0,0x111,301)
            wait(lambda:visible(main) and not iconic(main),"restore after minimize")
            for cycle in range(35):
                for i in [403,401,404,402,400,305,304]:
                    wait(lambda: ready(i),f"cycle {cycle} button {i}")
                    message(i,245)
                    if i == 304: wait(lambda: ready(400), "record restored")
                flush()
                time.sleep(.03)
                if cycle in [4,34]:
                    time.sleep(.4)
                    if cycle==4: baseline=usage()
                    else:
                        after=usage()
                        print('5 and 35 cycles',baseline,after)
                        for k in ('gdi','user'):assert after[k]<=baseline[k]+5,(k,baseline,after)
        message(0,0x111,117)
        assert app.wait(timeout=15)==0
        print('measure', key, json.dumps(result))
        return result
    finally:
        if app.poll() is None:app.terminate();app.wait(timeout=10)

user.SetProcessDPIAware()
period=C.WinDLL('winmm')
samples={'A':[],'B':[]}
try:
    assert period.timeBeginPeriod(1)==0
    for key in 'AB':
        run(key)
    for key in 'ABBA'*4:
        samples[key].append(run(key))
    for key,values in samples.items():
        summary={k:round(statistics.median(row[k] for row in values),3) for k in values[0]}
        print('MEDIAN',key,len(values),json.dumps(summary))
    for key in 'AB':
        print('IDLE',key,json.dumps(run(key,True)))
finally:
    period.timeEndPeriod(1)
