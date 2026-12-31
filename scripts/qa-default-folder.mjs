import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { randomBytes } from 'node:crypto';
import { spawn, execFileSync, execFile } from 'node:child_process';
import fs from 'node:fs/promises';
import {promisify} from 'node:util';
import path from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
const root=process.cwd(), profile=randomBytes(16).toString('hex'), port=38965, id='altro-qa-folder-'+profile;
console.log('QA profile',profile); 
const dir=path.join(root,'design-qa'), folder=path.join(dir,id), chosen=path.join(dir,id+'-chosen.bin');
await fs.mkdir(dir,{recursive:true}); await fs.mkdir(folder);
const exe=path.join(root,'src-tauri','target','release','Altro Browser.exe');
const payload=Buffer.from('Altro file picker test\n');
const server=createServer((req,res)=>{console.log('HTTP',req.url);
 if(req.url=='/'||req.url.startsWith('/?qa=')){res.setHeader('content-type','text/html');return res.end('<a id="cancel" href="/cancel">cancel</a> <a id="save" href="/save">save</a> <a id="auto" href="/auto">auto</a>');}
 if(['/cancel','/save','/auto'].includes(req.url)){
  res.setHeader('Content-Type','application/octet-stream');res.setHeader('Content-Disposition','attachment; filename="'+id+req.url.replace('/','-')+'.bin"');res.setHeader('Content-Length',payload.length);return res.end(payload);}
 res.writeHead(404).end();
});
await new Promise(r=>server.listen(0,'127.0.0.1',r));const url='http://127.0.0.1:'+server.address().port+'/';
async function until(fn,desc,ms=20000){const t=Date.now()+ms;let err;while(Date.now()<t){try{let v=await fn();if(v)return v}catch(e){err=e}await delay(100)}throw Error(desc+(err?' '+err:''))}
async function targets(){return fetch('http://127.0.0.1:'+port+'/json/list',{signal:AbortSignal.timeout(2000)}).then(r=>r.json())}
async function connect(target){
 const ws=new WebSocket(target.webSocketDebuggerUrl);await new Promise((r,j)=>{ws.onopen=r;ws.onerror=j});let seq=0;const pending=new Map();
 ws.onmessage=e=>{const x=JSON.parse(e.data);const p=pending.get(x.id);if(p){pending.delete(x.id);x.error?p.reject(Error(x.error.message)):p.resolve(x.result)}};
 const send=(method,params={})=>new Promise((resolve,reject)=>{let id=++seq;const t=setTimeout(()=>{pending.delete(id);reject(Error('CDP timeout '+method))},15000);pending.set(id,{resolve:v=>{clearTimeout(t);resolve(v)},reject:e=>{clearTimeout(t);reject(e)}});ws.send(JSON.stringify({id,method,params}))});
 const run=async expression=>{const r=await send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description??'eval failure');return r.result.value};
 return {send,run,close:()=>ws.close()};
}
let proc, chrome, page, autoPath;const generated=[];
async function start(){
 proc=spawn(exe,[],{env:{...process.env,ALTRO_QA_PROFILE:profile,WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port='+port+' --remote-debugging-address=127.0.0.1'},windowsHide:true,stdio:'ignore'});
 chrome=await connect(await until(async()=>(await targets()).find(x=>/^https?:\/\/tauri\.localhost\//.test(x.url)),'chrome target'));
 assert.equal(await until(()=>chrome.run("window.__TAURI_INTERNALS__?.invoke('plugin:app|identifier')"),'profile'), 'com.altro.altro-qa-'+profile);
}
const invoke=(name,args={})=>chrome.run('window.__TAURI_INTERNALS__.invoke('+JSON.stringify(name)+','+JSON.stringify(args)+')');
async function stop(){page?.close();chrome?.close();page=chrome=undefined;if(proc?.exitCode===null){const p=proc.pid;execFileSync('powershell.exe',['-NoProfile','-Command','$p=Get-Process -Id '+p+' -ErrorAction SilentlyContinue; if($p){$null=$p.CloseMainWindow();$null=$p.WaitForExit(6000)}'],{windowsHide:true,timeout:10000});if(proc.exitCode===null)proc.kill();await delay(1500)}}
let tabSeq=0; async function tab(){const fixtureUrl=url+'?qa='+ ++tabSeq;await invoke('tab_new',{input:fixtureUrl});page=await connect(await until(async()=>(await targets()).find(x=>x.url===fixtureUrl),'fixture page'));await until(()=>page.run('document.readyState==="complete" && !!document.getElementById("cancel")'),'fixture ready')}
async function click(name){const {x,y}=await until(()=>page.run('(()=>{let e=document.getElementById('+JSON.stringify(name)+');if(!e)return null;let r=e.getBoundingClientRect();let x=r.x+r.width/2,y=r.y+r.height/2;return document.elementFromPoint(x,y)===e?{x,y}:null})()'),'clickable '+name);await page.send('Input.dispatchMouseEvent',{type:'mousePressed',x,y,button:'left',buttons:1,clickCount:1});await page.send('Input.dispatchMouseEvent',{type:'mouseReleased',x,y,button:'left',buttons:0,clickCount:1})}
async function entry(name){return (await invoke('snapshot')).downloads.find(x=>x.url===url+name)}
function dialog(action,destination=chosen){let cmd='& { '+script+' } -BrowserPid '+proc.pid+' -Action '+action+' -Destination '+JSON.stringify(destination).replaceAll('\\\\','\\');return promisify(execFile)('powershell.exe',['-NoProfile','-Command',cmd],{windowsHide:true,encoding:'utf8',timeout:25000}).then(r=>r.stdout);}
const script=(await fs.readFile(path.join(root,'scripts','qa-folder-dialog.ps1'),'utf8')).replace(/^\uFEFF/,'');
try{
 await start();assert.equal((await invoke('snapshot')).askDownloadLocation,false);
 await delay(1200);
 const skipped=await until(()=>chrome.run('(()=>{let b=[...document.querySelectorAll("button")].find(e=>e.textContent.trim()==="Пропустить");if(b){b.click();return true}return false})()'),'skip migration').catch(()=>false);
 console.log('Skip data import:',skipped);
 // Use real settings UI, not direct command.
 await until(()=>chrome.run('(()=>{if(document.querySelector(".browser-menu"))return true;const b=document.querySelector("button[aria-label=Меню]");if(b)b.click();return false})()'),'menu');
 await chrome.run('[...document.querySelectorAll(".menu-item span")].find(e=>e.textContent==="Настройки").closest("button").click()');
 await until(()=>chrome.run('!!document.querySelector(".settings-page")'),'settings');
 await chrome.run('[...document.querySelectorAll(".settings-nav-item")].find(e=>e.textContent.trim()==="Загрузки").click()');
 await until(()=>chrome.run('!!document.querySelector(".settings-content [role=switch]")'),'download toggle');
 assert.equal((await invoke('snapshot')).downloadFolder,null);
 const clickChange=()=>chrome.run('[...document.querySelectorAll(".settings-content button")].find(b=>b.textContent.trim()==="Изменить").click()');
 console.log((await Promise.all([dialog('cancel'),clickChange()]))[0]);
 await until(()=>chrome.run('[...document.querySelectorAll(".settings-content button")].find(b=>b.textContent.trim()==="Изменить").disabled===false'),'cancelled picker');
 assert.equal((await invoke('snapshot')).downloadFolder,null);console.log('PASS folder picker cancellation');
 console.log((await Promise.all([dialog('folder',folder),clickChange()]))[0]);
 await until(async()=> (await invoke('snapshot')).downloadFolder===folder,'custom folder');
 const shot=await chrome.send('Page.captureScreenshot',{format:'png'});await fs.writeFile(path.join(dir,'folder-setting.png'),Buffer.from(shot.data,'base64'));console.log('PASS folder UI');
 await tab();const name=id+'-auto.bin', fullPath=path.join(folder,name);
 // A file already present under the suggested name must not be overwritten.
 const existing=Buffer.from('existing file'); await fs.writeFile(fullPath,existing);generated.push(fullPath);
 await page.send('Runtime.evaluate',{expression:'document.getElementById("auto").click()',userGesture:true,returnByValue:true});
 const custom=await until(async()=>{let e=await entry('auto');return e?.state==='completed'&&e},'custom folder download completed',30000);
 assert.equal(path.dirname(custom.path),folder);assert.equal(path.basename(custom.path),id+'-auto (1).bin');generated.push(custom.path);
 assert.deepEqual(await fs.readFile(custom.path),payload);assert.deepEqual(await fs.readFile(fullPath),existing);console.log('PASS download to custom folder, collision safe');
 await stop();await start();assert.equal((await invoke('snapshot')).downloadFolder,folder);console.log('PASS folder persisted after restart');
 await invoke('set_ask_download_location',{enabled:true});await tab();
 console.log((await Promise.all([dialog('save'),page.send('Runtime.evaluate',{expression:'document.getElementById("save").click()',userGesture:true,returnByValue:true})]))[0]);
 const saved=await until(async()=>{let e=await entry('save');return e?.state==='completed'&&e},'prompted download completed',30000);
 assert.equal(path.normalize(saved.path),chosen);assert.deepEqual(await fs.readFile(chosen),payload);console.log('PASS individual override');
 await invoke('set_ask_download_location',{enabled:false});
 assert.equal((await invoke('reset_download_folder')).downloadFolder,null); console.log('PASS reset default location');
 await tab();await page.send('Runtime.evaluate',{expression:'document.getElementById("cancel").click()',userGesture:true,returnByValue:true});
 const auto=await until(async()=>{let e=await entry('cancel');return e?.state==='completed'&&e},'default download completed',30000);
 assert.equal(path.basename(auto.path),id+'-cancel.bin');autoPath=auto.path;assert.deepEqual(await fs.readFile(autoPath),payload); console.log('PASS standard Downloads after reset');
 console.log('ALL PASS');
}finally{
 try {console.log('FINAL STATE', (await invoke('snapshot')).downloads)} catch (e) {console.log('snapshot failed',String(e))}; await stop();server.close();if(autoPath&&path.basename(autoPath)===id+'-cancel.bin')await fs.unlink(autoPath).catch(()=>{});await fs.unlink(chosen).catch(()=>{});for(const file of generated){if(path.dirname(file)===folder)await fs.unlink(file).catch(()=>{})};await fs.rmdir(folder).catch(()=>{});
}



