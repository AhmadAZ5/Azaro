let chosen = null;
const $ = id => document.getElementById(id);
function esc(s){return String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]))}
// 8x8 pixel icons, one string per row
const ICONS = {
  send:['10000000','11100000','11111000','11111111','11111111','11111000','11100000','10000000'],
  go:['01100000','01111000','01111110','01111111','01111111','01111110','01111000','01100000'],
  photo:['00111100','11111111','11100111','11011011','11011011','11100111','11111111','00000000'],
  file:['11111000','10001100','10001110','10000010','10111010','10000010','10111010','11111110'],
  inbox:['00011000','00011000','01111110','00111100','00011000','11000011','11000011','11111111'],
  changes:['00100000','01110000','00100000','00000000','00000000','00001110','00000000','00000000'],
  more:['00000000','00000000','00000000','11011011','11011011','00000000','00000000','00000000']
};
function icon(n){return '<svg viewBox="0 0 8 8" aria-hidden="true">'+ICONS[n].map((r,y)=>[...r].map((c,x)=>c==='1'?`<rect x="${x}" y="${y}" width="1" height="1"/>`:'').join('')).join('')+'</svg>'}
// Redraw only what changed, so a refresh never moves what is being read
function paint(el, html){
  if(el._html === html) return false;
  el.innerHTML = el._html = html;
  return true;
}
function showNotice(msg, isErr){
  const n = $('notice');
  n.textContent = msg || '';
  n.className = isErr ? 'err' : '';
  n.style.display = msg ? 'block' : 'none';
}
async function post(url, payload){
  try{
    const r = await fetch(url,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
    if(r.status===401){location.reload();return false}
    const data = await r.json().catch(()=>({}));
    if(!data.ok){showNotice(data.error || 'That did not work ('+r.status+')', true);return false}
    showNotice('');
    return true;
  }catch(_){showNotice('Cannot reach Zwake', true);return false}
}
function pick(input){
  chosen = input.files[0] || null;
  input.value = '';
  $('picked').style.display = chosen ? 'flex' : 'none';
  if(chosen) $('pickname').textContent = chosen.name + ': send alone to save on the PC, or add words for the agent';
}
function unpick(){pick({files:[],value:''})}
// false: it failed and the notice says why. to: 'agent' or 'pc'
async function upload(to){
  showNotice('Sending ' + chosen.name + '...');
  try{
    const r = await fetch('/api/upload?to=' + to + '&name=' + encodeURIComponent(chosen.name),{method:'POST',body:chosen});
    const data = await r.json();
    if(!data.ok) throw new Error(data.error);
    unpick();
    showNotice('');
    return data.path;
  }catch(err){showNotice('Upload failed: ' + err.message, true);return false}
}
function fileGrid(files){
  if(!files.length) return 'Nothing yet. Drop a file into Zwake Inbox\\To phone on the PC.';
  return '<div class="grid">' + files.map(n=>{
    const url = '/api/file?name=' + encodeURIComponent(n);
    const view = /\.(png|jpe?g|gif|webp|bmp|heic)$/i.test(n) ? `<img src="${url}" alt="" loading="lazy">` : `<div class="doc">${icon('file')}</div>`;
    return `<a href="${url}" download>${view}${esc(n)}</a>`;
  }).join('') + '</div>';
}
// each app serves its own tab on its own port
const TABS = {Zwake:7750, Code:7730};
function tabs(here){
  const nav = document.querySelector('nav');
  nav.innerHTML = Object.keys(TABS).map(n=>`<button type="button" class="${n===here?'on':''}" data-t="${n}">${n}</button>`).join('');
  nav.onclick = async e => {
    const name = e.target.dataset.t;
    if(!name || name === here) return;
    const url = `${location.protocol}//${location.hostname}:${TABS[name]}/`;
    // asked first, so a closed app shows a line here and not an error page
    try{await fetch(url + 'icon.png',{mode:'no-cors'});location.href = url}
    catch(_){showNotice('Open ' + (name==='Code'?'Zwake Code':'Zwake') + ' on the PC to use this tab', true)}
  };
}
