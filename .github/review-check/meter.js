'use strict';
// No playback, network access, microphone, browser storage or speech recognition.
const testAudio = (() => {
  const maxSec = 45, tones = [520, 1380], minAmp = 0.0001;
  const check = (ok, reason) => { if (!ok) throw new Error(reason); };
  const invalid = 'Нужен WAV из папки записи Studio, PCM 16 бит.';
  const seconds = n => n.toFixed(1).replace('.', ',') + ' с';
  const db = x => Math.min(120, Math.round(20 * Math.log10(Math.max(1e-6,x))));
  const median = a => [...a].sort((x,y) => x-y)[Math.floor(a.length/2)];
  function pattern(k) {
    let v = [520, 1380][k];
    return Array.from({length:600}, () => {
      v = (1664525*v + 1013904223) >>> 0;
      return 390 + 19*(v >>> 27);
    });
  }
  // The amplitude changes at zero crossings every tenth of a second. This
  // deterministic sequence lets us find a cut without wall clock metadata.
  const code = [pattern(0),pattern(1)];
  async function measure(file) {
    check(file && file.size >= 44,invalid);
    const head = new DataView(await file.slice(0,65536).arrayBuffer());
    const word = i => String.fromCharCode(...new Uint8Array(head.buffer,i,4));
    check(word(0)==='RIFF' && word(8)==='WAVE',invalid);
    let rate=0, ch=0, stride=0, start=0, length=0;
    for(let p=12;p+8<=head.byteLength;) {
      const id=word(p), n=head.getUint32(p+4,true); p+=8;
      if(id==='fmt ') {
        check(n>=16 && p+16<=head.byteLength && head.getUint16(p,true)===1 && head.getUint16(p+14,true)===16,invalid);
        ch=head.getUint16(p+2,true); rate=head.getUint32(p+4,true); stride=head.getUint16(p+12,true);
        check([1,2].includes(ch) && rate>=8000 && rate<=192000 && stride===ch*2,invalid);
      }
      if(id==='data') {start=p;length=n;break}
      p += n + (n%2);
    }
    check(start && rate && length%stride===0,invalid);
    check(start+length<=file.size,'Файл неполный. Заверши запись и скопируй все дорожки.');
    const duration=length/stride/rate;
    check(duration>=1 && duration<=maxSec,'Ожидается тестовая запись длительностью от 1 до 45 секунд.');
    const frames=Math.floor(duration*10+1e-8);
    const raw=new DataView(await file.slice(start,start+length).arrayBuffer());
    const table=tones.map(hz => {
      const x=new Float64Array(Math.ceil(rate/10)),y=new Float64Array(x.length);
      for(let i=0;i<x.length;i++){const t=2*Math.PI*hz*i/rate;x[i]=Math.cos(t);y[i]=Math.sin(t)}
      return [x,y];
    });
    const rms=[], levels=[], peaks=Array.from({length:ch},()=>[0,0]);
    for(let f=0;f<frames;f++) {
      const first=Math.floor(f*rate/10), count=Math.floor((f+1)*rate/10)-first;
      let power=0;
      const channels=[];
      for(let c=0;c<ch;c++) {
        let x0=0,y0=0,x1=0,y1=0,sum=0;
        for(let i=0;i<count;i++) {
          const z=raw.getInt16((first+i)*stride+c*2,true);
          x0+=z*table[0][0][i];y0+=z*table[0][1][i];
          x1+=z*table[1][0][i];y1+=z*table[1][1][i];sum+=z*z;
        }
        const scale=2/(32768*count);
        const amps=[Math.hypot(x0,y0)*scale,Math.hypot(x1,y1)*scale];
        for(let t=0;t<2;t++)peaks[c][t]=Math.max(peaks[c][t],amps[t]);
        channels.push(amps);
        power=Math.max(power,Math.sqrt(sum/count)/32768);
      }
      levels.push(channels);rms.push(power);
    }
    return {duration,ch,rate,frames,levels,rms,peaks};
  }
  function info(track,k) {
    const own=Math.min(...track.peaks.map(p=>p[k]));
    const ratio=Math.min(...track.peaks.map(p=>p[k]/Math.max(1e-10,p[1-k])));
    const active=track.levels.map(row=>row.every((ch,c)=>ch[k]>=Math.max(minAmp,track.peaks[c][k]*0.18)));
    const amp=track.levels.map(row=>row.reduce((s,p)=>s+p[k],0)/row.length);
    return {own,ratio,active,amp,ok:own>=minAmp && ratio>=10};
  }
  function spans(active) {
    const ranges=[];let from=null;
    for(let i=0;i<=active.length;i++){
      if(active[i] && from===null)from=i;
      if(!active[i] && from!==null){ranges.push([from,i]);from=null}
    }
    return ranges;
  }
  // Locate two seconds of amplitude steps in the 60 s test file. Interpolate
  // adjacent steps for fractional cuts between render and capture clocks.
  function locate(amplitude, start, k) {
    const samples=amplitude.slice(start,start+20),n=samples.length;
    if(n!==20)return null;
    const mean=samples.reduce((s,v)=>s+v,0)/n;
    const z=samples.map(v=>v-mean), norm=z.reduce((s,v)=>s+v*v,0);
    if(!mean || norm<0.002*n*mean*mean)return null;
    const ref=code[k],scores=[];
    let best=0, position=0;
    for(let j=0;j+n<ref.length;j++){
      let x=0,y=0,xx=0,xy=0,yy=0,p=0,q=0;
      for(let i=0;i<n;i++){
        const u=ref[j+i],v=ref[j+i+1];
        x+=u;y+=v;xx+=u*u;xy+=u*v;yy+=v*v;p+=u*z[i];q+=v*z[i];
      }
      xx-=x*x/n;xy-=x*y/n;yy-=y*y/n;
      let top=0;
      for(let h=0;h<=10;h++){
        const l=10-h;
        const corr=(p*l+q*h)/Math.sqrt(norm*(xx*l*l+2*xy*h*l+yy*h*h));
        top=Math.max(top,corr);
        if(corr>best){best=corr;position=j+h/10}
      }
      scores.push(top);
    }
    if(best<0.96 || scores.some((c,j)=>Math.abs(j-position)>2 && best-c<0.025))return null;
    return (position-start)/10;
  }
  function analyze(a,b,mic=null) {
    const rows=[];
    const add=(id,state,name,note)=>rows.push({id,state,name,note});
    const tracks=mic?[a,b,mic]:[a,b];
    const spread=Math.max(...tracks.map(v=>v.duration))-Math.min(...tracks.map(v=>v.duration));
    const aligned=spread<=0.003;
    add('time',aligned?'ok':'bad','Длительность',aligned ?
      seconds(a.duration)+' на каждой дорожке. Разница '+(1000*spread).toFixed(2).replace('.',',')+' мс.' :
      'Длина файлов отличается больше чем на 3 мс. Проверь, что все WAV из одного сеанса.');
    const x=info(a,0), y=info(b,1);
    const both=x.active.map((on,i)=>on && y.active[i]);
    const common=spans(both);
    const strong=common.filter(([i,j])=>j-i>=23);
    const largest=Math.max(0,...common.map(([i,j])=>j-i));
    const clean=x.ok && y.ok && largest>=10;
    const swapped=info(a,1).ok && info(b,0).ok;
    const bothPresent=x.own>=minAmp && y.own>=minAmp;
    add('channels',clean?'ok':swapped||!bothPresent||x.ok&&y.ok?'warn':'bad','Разделение приложений',
      clean ? 'Оба тона звучали вместе '+seconds(largest/10)+' подряд. Свой тон сильнее соседнего минимум на '+Math.min(db(x.ratio),db(y.ratio))+' дБ.' :
      swapped ? 'Похоже, A и B перепутаны. Поменяй файлы местами.' :
      !bothPresent ? 'Не нашёл один из двух тонов во всех каналах. Проверь выбор источников и уровни.' :
      !x.ok||!y.ok ? 'В одной из дорожек слишком громко слышен соседний тон. Проверь, что плееры разные и общий звук выключен.' :
      'Не удалось найти секунду одновременного звучания. Запусти оба плеера вместе.');
    const usable=aligned&&clean;
    const ceiling=Math.max(...a.rms)*0.05;
    const silence=a.rms.map((r,i)=>r<ceiling && y.active[i]);
    const muted=spans(silence).filter(([i,j])=>j-i>=9 && common.some(([l,r])=>r<=i && r-l>=10) && common.some(([l,r])=>l>=j && r-l>=10));
    add('mute',usable&&muted.length?'ok':'warn','Заглушение A', usable&&muted.length ?
      'Сигнал A затих на '+seconds(Math.max(...muted.map(([l,r])=>r-l))/10)+', B продолжал звучать. Затем A вернулся.' :
      'Нужна тишина на A в течение двух секунд, пока B звучит. Сними заглушение до паузы.');
    let cuts=[];
    if(usable&&strong.length && strong.at(-1)[1]-strong[0][0]>=48){
      for(const [k,signal] of [x,y].entries()){
        const from=locate(signal.amp,strong[0][0]+2,k);
        const to=locate(signal.amp,strong.at(-1)[1]-22,k);
        if(from!==null && to!==null)cuts.push(to-from);
      }
    }
    const paused=cuts.length===2&&Math.abs(cuts[1]-cuts[0])<0.16&&Math.min(...cuts)>0.85&&Math.max(...cuts)<6;
    add('pause',paused?'ok':'warn','Общая пауза', paused ?
      'По меткам в обоих сигналах пропущено '+seconds((cuts[0]+cuts[1])/2)+'.' :
      'Не подтвердил общий пропуск от 1 до 6 с. Используй оба WAV из набора. Дай им звучать по три секунды в начале и в конце.');
    if(mic) {
      let leak=false, audible=false;
      if(usable&&strong.length){
        const i=strong[0][0]+2;
        const baseline=median(mic.rms.slice(i,i+12));
        leak=[0,1].some(k=>{
          const test=mic.levels.slice(i,i+12).map(frame=>Math.max(...frame.map(c=>c[k])));
          const ref=median([x,y][k].amp.slice(i,i+12));
          return median(test)>Math.max(0.00012,ref*0.1);
        });
        const speech=mic.rms.slice(i+15).filter(level=>level>Math.max(0.002,3.2*baseline));
        audible=speech.length>=3;
      }
      const state=usable&&strong.length&&!leak&&audible?'ok':'warn';
      add('mic',state,'Микрофон', !usable || !strong.length ? 'Сначала проверь обе дорожки плееров.' :
        leak ? 'В начале слышен тестовый тон. Проверь наушники. По файлу нельзя установить, как он попал на вход.' :
        !audible ? 'Не нашёл явного роста громкости. Сохраняй тишину в начале, затем произнеси несколько слов.' :
        'После тихого начала появился звук. В начале не обнаружены сильные тестовые тоны. Содержание речи не проверялось.');
    }
    return rows;
  }
  return {measure,analyze,info,pattern,locate};
})();
