"""Build the optional offline speaker separation check. Python standard library only."""
from pathlib import Path
from io import BytesIO
import wave,math,hashlib,struct,base64,sys,zipfile
HERE=Path(__file__).resolve().parent
ASSETS=Path('Design/Icons/Hint-Series/52-Pulse-Straight')
def b64(b):return base64.b64encode(b).decode('ascii')
def pattern(hz):
    v=hz
    for n in range(600):
        v=(1664525*v+1013904223)&0xffffffff
        yield 390+19*(v>>27)
def tone(hz):
    rate=48000
    # One 100-ms step contains an integral number of cycles.
    scale=[math.sin(2*math.pi*hz*i/rate) for i in range(rate//10)]
    lut={}
    dst=BytesIO()
    with wave.open(dst,'wb') as w:
        w.setparams((1,2,rate,0,'NONE','NONE'))
        for n,level in enumerate(pattern(hz)):
            if n in (0,599):
                shape=[min(1,(i if n==0 else len(scale)-1-i)/960) for i in range(len(scale))]
                vals=(round(v*level*shape[i]) for i,v in enumerate(scale))
                piece=struct.pack('<4800h',*vals)
            else:
                if level not in lut:
                    lut[level]=struct.pack('<4800h',*(round(v*level) for v in scale))
                piece=lut[level]
            w.writeframesraw(piece)
    return dst.getvalue()
def make(dest):
    dest.mkdir(exist_ok=True,parents=True)
    for speaker,hz in zip('AB',[520,1380]):
        name=f'{speaker}-{hz}.wav'
        (dest/name).write_bytes(tone(hz))
    js='\n'.join((HERE/f).read_text(encoding='utf8') for f in ['meter.js','screen.js'])
    css=(HERE/'style.css').read_text(encoding='utf8')
    page=(HERE/'index.html').read_text(encoding='utf8')
    for key,value in [('icon',b64((ASSETS/'AppIcon.png').read_bytes())),('sha',b64(hashlib.sha256(js.encode()).digest())),('style',css),('script',js)]:
        assert '@'+key+'@' in page
        page=page.replace('@'+key+'@',value)
    assert 'src="http' not in page and 'fetch(' not in page and 'getUserMedia' not in page
    assert "connect-src 'none'" in page and '<script>'+js+'</script>' in page
    (dest/'Check.html').write_bytes(page.encode('utf8'))
    (dest/'README.txt').write_bytes(b'\xef\xbb\xbf'+(HERE/'guide.txt').read_text(encoding='utf8').replace('\n','\r\n').encode())
    (dest/'LICENSE.txt').write_bytes(Path('LICENSE').read_text(encoding='utf8').encode('utf8'))
    name='DickTator-AudioCheck.zip'
    zpath=dest.parent/name
    with zipfile.ZipFile(zpath,'w') as archive:
        for file in ['Check.html','A-520.wav','B-1380.wav','README.txt','LICENSE.txt']:
            info=zipfile.ZipInfo('DickTator-AudioCheck/'+file,date_time=(2026,12,31,0,0,0))
            info.create_system=3
            info.external_attr=0o100644<<16
            archive.writestr(info,(dest/file).read_bytes(),compress_type=zipfile.ZIP_DEFLATED,compresslevel=9)
    value=hashlib.sha256(zpath.read_bytes()).hexdigest()+'  '+name+'\n'
    zpath.with_name(name+'.sha256').write_bytes(value.encode('ascii'))
    print(value,end='')
if __name__=='__main__':
    make(Path(sys.argv[1]).resolve()/'DickTator-AudioCheck')
