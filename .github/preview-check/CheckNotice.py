import ctypes as c, ctypes.wintypes as w, os, subprocess as sp, time, tempfile, zipfile
from pathlib import Path
assert os.name=='nt' and os.environ['GITHUB_REPOSITORY']=='PCDCK/DickTator'
assert os.environ['RUNNER_ENVIRONMENT']=='github-hosted' and os.environ['GITHUB_ACTOR']=='PCDCK'
assert os.environ['GITHUB_REF']=='refs/heads/publish/studio-v0.5.0-preview.2'
u=c.WinDLL('user32',use_last_error=True)
k=c.WinDLL('kernel32',use_last_error=True)
enum=c.WINFUNCTYPE(w.BOOL,w.HWND,w.LPARAM)
def fn(lib,n,ret,*args):
    proc=getattr(lib,n)
    proc.argtypes=args
    proc.restype=ret
    return proc
mutex=fn(k,'CreateMutexW',w.HANDLE,c.c_void_p,w.BOOL,w.LPCWSTR)
release=fn(k,'CloseHandle',w.BOOL,w.HANDLE)
owner=fn(u,'GetWindowThreadProcessId',w.DWORD,w.HWND,c.POINTER(w.DWORD))
caption=fn(u,'GetWindowTextW',c.c_int,w.HWND,w.LPWSTR,c.c_int)
visible=fn(u,'IsWindowVisible',w.BOOL,w.HWND)
enum_top=fn(u,'EnumWindows',w.BOOL,enum,w.LPARAM)
item=fn(u,'GetDlgItem',w.HWND,w.HWND,c.c_int)
button=fn(u,'FindWindowExW',w.HWND,w.HWND,w.HWND,w.LPCWSTR,w.LPCWSTR)
getid=fn(u,'GetDlgCtrlID',c.c_int,w.HWND)
post=fn(u,'PostMessageW',w.BOOL,w.HWND,w.UINT,w.WPARAM,w.LPARAM)
send=fn(u,'SendMessageTimeoutW',w.LPARAM,w.HWND,w.UINT,w.WPARAM,w.LPVOID,w.UINT,w.UINT,c.POINTER(c.c_size_t))
position=fn(u,'SetWindowPos',w.BOOL,w.HWND,w.HWND,c.c_int,c.c_int,c.c_int,c.c_int,w.UINT)
def own(h,proc):
    p=w.DWORD()
    return proc.poll() is None and owner(h,c.byref(p)) and p.value==proc.pid
def await_result(proc,key,check):
    until=time.monotonic()+20
    while proc.poll() is None and time.monotonic()<until:
        result=check()
        if result:return result
        time.sleep(.04)
    raise RuntimeError('No '+key+', process status '+str(proc.poll()))
def find(proc,notice):
    hits=[]
    @enum
    def window(h,l):
        if own(h,proc) and visible(h):
            text=c.create_unicode_buffer(64)
            caption(h,text,64)
            if text.value=='DickTator':
                if notice:
                    b=button(h,None,'Button',None)
                    if b and visible(b) and not item(h,410):hits.append(h)
                elif item(h,410) and visible(item(h,304)):hits.append(h)
        return not hits
    enum_top(window,0)
    return hits[0] if hits else None
def read(proc,win,ident):
    assert own(win,proc)
    x=item(win,ident)
    if not x:return ''
    assert own(x,proc)
    value=c.create_unicode_buffer(1024)
    result=c.c_size_t()
    assert send(x,13,1024,c.cast(value,w.LPVOID),2,5000,c.byref(result))
    return value.value
def check(exe,src,lang):
    procs=[]
    def run(*a):
        proc=sp.Popen([exe,*a],env={**os.environ,'DICKTATOR_UI_LANGUAGE':lang})
        procs.append(proc)
        return proc
    held=None
    try:
        c.set_last_error(0)
        held=mutex(None,False,r'Local\DickTator.offline')
        assert held and c.get_last_error()!=183
        stale=run(src)
        warning=await_result(stale,'visible notice',lambda:find(stale,True))
        b=button(warning,None,'Button',None)
        assert b and own(b,stale)
        native=getid(b)
        assert release(held)
        held=None
        primary=run()
        window=await_result(primary,'compact primary',lambda:find(primary,False))
        assert own(warning,stale) and visible(warning)
        assert position(warning,-1,0,0,0,0,0x13)
        assert run(src).wait(20)==0
        title='Files' if lang=='en' else '\u0424\u0430\u0439\u043b\u044b'
        await_result(primary,'correct Explorer request',lambda:read(primary,window,410)==title and src.name in read(primary,window,460))
        assert own(warning,stale) and visible(warning) and post(warning,0x10,0,0)
        assert stale.wait(12)==0
        assert own(window,primary) and post(window,0x111,117,0)
        assert primary.wait(12)==0
        print('Correct file forwarded while older alert remained visible',lang,'native button ID',native)
    finally:
        if held:release(held)
        for proc in procs:
            if proc.poll() is None:
                proc.kill()
                proc.wait(10)
exe=Path(os.environ['RUNNER_TEMP'])/'Preview \u042f test'/'DickTator.exe'
with zipfile.ZipFile('dist/DickTator-windows-x64.zip') as archive:
    assert exe.is_file() and exe.read_bytes()==archive.read('DickTator.exe')
with tempfile.TemporaryDirectory(dir=os.environ['RUNNER_TEMP']) as root:
    for lang in ['en','ru']:
        src=Path(root)/('File \u042f '+lang+'.srt')
        source=b'1\r\n00:00:00,100 --> 00:00:00,900\r\nWelcome back.\r\n'
        src.write_bytes(source)
        check(exe,src,lang)
        assert src.read_bytes()==source
