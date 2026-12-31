'use strict';
const vm=require('node:vm'),fs=require('node:fs'),p=require('node:path'),assert=require('node:assert/strict');
const lab=vm.runInNewContext(fs.readFileSync(p.join(__dirname,'meter.js'),'utf8')+'\n testAudio;');
const root=p.resolve(process.argv[2],'DickTator-AudioCheck');
const file=n=>new Blob([fs.readFileSync(p.join(root,n))]);
const src=['A-520.wav','B-1380.wav'].map(n=>fs.readFileSync(p.join(root,n)));
const {sin,PI}=Math;
function fixture(track,channels=2,opts={}) {
  const {rate=48000,step=2.1,delay=0.041, duration=11,mute=true,scale=1,leak=0,quiet=false,reverse=false,offset=3.061}=opts;
  const hz=[520,1380][track];
  const code=[lab.pattern(0),lab.pattern(1)];
  const count=Math.round(rate*duration),pcm=Buffer.alloc(44+count*2*channels);
  src[0].copy(pcm,0,0,44);
  pcm.writeUInt32LE(pcm.length-8,4);pcm.writeUInt16LE(channels,22);pcm.writeUInt32LE(rate,24);
  pcm.writeUInt32LE(rate*2*channels,28);pcm.writeUInt16LE(2*channels,32);pcm.writeUInt32LE(count*2*channels,40);
  for(let i=0;i<count;i++){
    const t=i/rate,dt=t-delay+offset+(t>=6.3?step:0);
    let u=0,extra=0;
    if(track===2) {
      if(t>=3.1&&t<5.8&&!quiet)u=1100*sin(2*PI*243*t)+2000*sin(2*PI*356*t);
      extra=900*leak*sin(2*PI*520*t);
    }else if(t>=delay && (track!==0 || !mute || t<3.45 || t>=5.42)){
      u=(code[track][Math.floor(10*dt)]??0)*sin(2*PI*hz*dt)*scale;
      extra=leak*700*sin(2*PI*(track?520:1380)*dt);
    }
    for(let c=0;c<channels;c++){
      const z=(reverse&&c===1?-u:u)+(c===channels-1?extra:0);
      pcm.writeInt16LE(Math.round(z),44+(i*channels+c)*2);
    }
  }
  return new Blob([pcm]);
}
const allOK=x=>x.every(r=>r.state==='ok');
async function main(){
 const orig=await Promise.all(['A-520.wav','B-1380.wav'].map(n=>file(n)));
 const read=(...args)=>lab.measure(fixture(...args));
 await assert.rejects(lab.measure(orig[0]),/45/);
 for(let k=0;k<2;k++){
    const copy=src[k].subarray(0,44+48000*2*10);
    copy.writeUInt32LE(copy.length-44,40);
    const rec=await lab.measure(new Blob([copy]));
    assert(lab.info(rec,k).ok);
    assert(Math.abs(lab.locate(lab.info(rec,k).amp,8,k))<.025);
 }
 const [a,b,m]=await Promise.all([read(0,2,{reverse:true}),read(1,2,{offset:13.419,delay:.173,rate:44100}),read(2,1,{rate:16000})]);
 console.log(lab.analyze(a,b,m));
 assert(allOK(lab.analyze(a,b,m)));
 assert(allOK(lab.analyze(a,b)));
 const get=(rows,id)=>rows.find(x=>x.id===id).state;
 const fail=(rows,id)=>assert.notEqual(get(rows,id),'ok',id);
 fail(lab.analyze(b,a),'channels');
 fail(lab.analyze(a,a),'channels');
 fail(lab.analyze(await read(0,2,{mute:false}),b),'mute');
 fail(lab.analyze(await read(0,1,{step:0}),await read(1,1,{step:0})),'pause');
 fail(lab.analyze(a,await read(1,2,{step:3.1})),'pause');
 fail(lab.analyze(a,b,await read(2,2,{quiet:true})),'mic');
 fail(lab.analyze(a,b,await read(2,2,{leak:0.3})),'mic');
 fail(lab.analyze(a,await read(1,2,{duration:12})),'time');
 fail(lab.analyze(a,await read(1,2,{scale:0})),'channels');
 assert.equal(get(lab.analyze(await read(0,2,{leak:.35}),b),'channels'),'bad');
 assert.equal(get(lab.analyze(await read(0,2,{leak:.009}),b),'channels'),'ok');
 const broken=fixture(0).slice(0,125);
 await assert.rejects(lab.measure(broken),/неполный/);
 await assert.rejects(lab.measure(new Blob(['broken'])),/WAV/);
 for(const n of [0,1,2,3,4,5,6,7,8,9,10,11]){
    const a=await read(0,2,{rate:[8000,16000,44100,48000][n%4],delay:0.023*n,offset:7.249+n*.53,step:1.311+n*.141,reverse:n%2===0,scale:0.24+n/8});
    const b=await read(1,2,{rate:[44100,22050,12000,96000][n%4],delay:.185,offset:13.299+n*1.241,step:1.322+n*.141,scale:.29+n/10});
    const rows=lab.analyze(a,b);
    assert(allOK(rows),JSON.stringify([n,rows]));
 }
 console.log('Analyzer checks passed: markers, silence, mic, phase, rates, mix, invalid WAV and timing');
}
main().catch(e=>{console.error(e);process.exitCode=1});
