const byId=id=>document.getElementById(id);
const cards=Array.from(document.querySelectorAll('.track'));
const inputs=[], captions=[], meters=[], buttons=[];
const models=[null,null,null], revisions=[0,0,0];
const labels=['Микрофон','Плеер A','Плеер B'];
const states={ok:'Пройдено',warn:'Проверить',bad:'Проблема'};
const symbols={ok:'✓',warn:'!',bad:'×'};
const active=()=>byId('with').checked?[0,1,2]:[1,2];
function draw(i) {
  const wave=meters[i], data=models[i];
  const w=wave.width=Math.max(48,Math.ceil(wave.clientWidth*2));
  const h=wave.height=Math.max(48,Math.ceil(wave.clientHeight*2));
  const ctx=wave.getContext('2d');
  ctx.fillStyle=getComputedStyle(cards[i]).getPropertyValue('--accent').trim();
  ctx.globalAlpha=data?1:0.38;
  const columns=Math.max(8,Math.floor(w/7));
  const ref=data?Math.max(0.0002,...data.rms):1;
  for(let j=0;j<columns;j++){
    const n=data?data.rms.length:1;
    const from=Math.floor(j*n/columns),to=Math.max(from+1,Math.floor((j+1)*n/columns));
    const power=data?Math.max(...data.rms.slice(from,to))/ref:0;
    const bar=Math.max(3,Math.round((h-14)*Math.sqrt(power)));
    ctx.fillRect(Math.floor((j+0.5)*w/columns)-1.5,(h-bar)/2,3,bar);
  }
}
function clear(i){
  ++revisions[i];
  models[i]=null;
  inputs[i].value='';
  cards[i].removeAttribute('data-state');
  captions[i].textContent='Файл не выбран';
  buttons[i].textContent='Выбрать track-0'+(i+(byId('with').checked?1:0))+'.wav';
  draw(i);
}
function summary(rows){
  byId('summary').value=rows.length?[
    'DickTator Studio 0.5 Preview 1',
    byId('with').checked?'Микрофон и два плеера.':'Два плеера.',
    ...rows.map(r=>r.name+' ('+states[r.state]+'). '+r.note),
    'Остановка при закрытии плеера B '+(byId('exit').checked?'подтверждена вручную.':'не подтверждена вручную.')
  ].join('\n'):'';
}
function refresh(){
  const ids=active(), count=ids.filter(i=>models[i]).length;
  const area=byId('result'), h=byId('headline'), desc=byId('detail'), list=byId('checks');
  list.replaceChildren();
  byId('manual').hidden=count!==ids.length;
  if(count!==ids.length){
    area.dataset.state='wait';
    h.textContent='Выбрано '+count+' из '+ids.length;
    desc.textContent='Добавь '+ids.filter(i=>!models[i]).map(i=>'«'+labels[i]+'»').join(', ')+'.';
    summary([]);return;
  }
  byId('guide').open=false;
  const rows=testAudio.analyze(models[1],models[2],models[0]);
  const done=rows.filter(r=>r.state==='ok').length;
  const bad=rows.some(r=>r.state==='bad');
  area.dataset.state=bad?'bad':done===rows.length?'ok':'warn';
  h.textContent=done===rows.length?'Проверки WAV пройдены':'Пройдено '+done+' из '+rows.length+' проверок WAV';
  desc.textContent=done===rows.length?'Отдельно отметь, как Studio отреагировала на закрытие плеера B.':'Проверь отмеченные пункты и при необходимости повтори запись.';
  for(const r of rows){
    const line=document.createElement('div'), mark=document.createElement('span'), title=document.createElement('strong'), note=document.createElement('p');
    mark.textContent=symbols[r.state];mark.setAttribute('aria-label',states[r.state]);title.textContent=r.name;
    note.textContent=r.note;line.className='test';line.dataset.state=r.state;
    line.append(mark,title,note);list.append(line);
  }
  summary(rows);
}
function reset(){
  const mic=byId('with').checked;
  cards[0].hidden=!mic;byId('tracks').classList.toggle('pair',!mic);
  byId('exit').checked=false;byId('report').open=false;byId('guide').open=true;
  byId('micStep').textContent=mic?'выбери микрофон, затем':'отключи микрофон, затем';
  byId('speak').hidden=!mic;
  cards.forEach((_,i)=>clear(i));
  refresh();
}
async function checkFile(i,file) {
  if(!file||!active().includes(i))return;
  clear(i);
  byId('exit').checked=false;
  byId('report').open=false;
  const token=revisions[i];
  captions[i].textContent='Измеряю…';refresh();
  try{
    if(/^(A-520|B-1380)\.wav$/i.test(file.name))throw Error('Это тестовый тон. Выбери запись Studio.');
    const data=await testAudio.measure(file);
    if(token!==revisions[i])return;
    models[i]=data;
    cards[i].dataset.state='ready';
    captions[i].textContent=file.name+' · '+(data.ch===2?'стерео':'моно')+' · '+(data.rate/1000).toLocaleString('ru-RU')+' кГц · '+data.duration.toFixed(1).replace('.',',')+' с';
    buttons[i].textContent='Заменить WAV';
    draw(i);refresh();
  }catch(e){
    if(token!==revisions[i])return;
    models[i]=null;cards[i].dataset.state='bad';captions[i].textContent=e.message||'Не удалось прочитать WAV.';
    refresh();
  }
}
for(const [i,card] of cards.entries()){
  const pick=document.createElement('label'), input=document.createElement('input'), btn=document.createElement('span'), caption=document.createElement('p'), wave=document.createElement('canvas');
  pick.className='pick';input.type='file';input.accept='.wav,audio/wav,audio/x-wav';input.setAttribute('aria-label',labels[i]+'. Выбрать WAV');
  caption.className='detail';caption.setAttribute('role','status');wave.setAttribute('aria-hidden','true');
  pick.append(input,btn);card.append(wave,pick,caption);
  inputs.push(input);meters.push(wave);captions.push(caption);buttons.push(btn);
  input.onchange=()=>checkFile(i,input.files[0]);
  card.ondragover=e=>{e.preventDefault();card.classList.add('hover')};
  card.ondragleave=()=>card.classList.remove('hover');
  card.ondrop=e=>{e.preventDefault();card.classList.remove('hover');checkFile(i,e.dataTransfer.files[0])};
}
window.addEventListener('dragover',e=>e.preventDefault());
window.addEventListener('drop',e=>e.preventDefault());
window.addEventListener('resize',()=>active().forEach(draw));
window.matchMedia('(prefers-color-scheme:dark)').addEventListener('change',()=>active().forEach(draw));
byId('exit').onchange=refresh;
byId('select').onclick=()=>{byId('summary').focus();byId('summary').select()};
byId('reset').onclick=reset;
byId('with').onchange=reset;byId('without').onchange=reset;
reset();
