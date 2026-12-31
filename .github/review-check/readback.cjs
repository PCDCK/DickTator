'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),p=require('node:path'),vm=require('node:vm');
const path=process.argv[2],session=process.argv[3];
const page=fs.readFileSync(p.join(path,'Check.html'),'utf8'),js=page.split('<script>')[1].split('</script>')[0];
const sum=require('node:crypto').createHash('sha256').update(js).digest('base64');
assert(page.includes("script-src 'sha256-"+sum+"'"));
const meter=fs.readFileSync(p.join(__dirname,'meter.js'),'utf8').replaceAll('\r\n','\n');
assert(js.startsWith(meter));
const api=vm.runInNewContext(meter+'\n testAudio;');
async function run(){
 const [a,b]=await Promise.all([1,2].map(i=>api.measure(new Blob([fs.readFileSync(p.join(session,'track-0'+i+'.wav'))]))));
 const result=api.analyze(a,b);
 console.log('Result of the packaged analyzer against the Windows recordings');
 for(const r of result)console.log(r.id,r.state,r.note);
 assert(result.length===4&&result.every(x=>x.state==='ok'));
 assert(!api.analyze(b,a).every(x=>x.state==='ok'));
 console.log('Both WAVs, signal separation, mute, synchronized pause and reversed file rejection passed');
}
run().catch(e=>{console.error(e);process.exitCode=1});
