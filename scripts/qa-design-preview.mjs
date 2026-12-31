import assert from "node:assert/strict";
import {writeFileSync} from "node:fs";
import {setTimeout as delay} from "node:timers/promises";
const targets = await fetch("http://127.0.0.1:38952/json/list").then(r=>r.json());
const target=targets.find(t=>t.type==="page" && t.url.startsWith("http://127.0.0.1:1427/"));
assert(target,"Isolated demo page not found");
const ws=new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.onopen=ok;ws.onerror=fail});
const pending=new Map();let id=0;
ws.onmessage=({data})=>{const m=JSON.parse(data), w=pending.get(m.id);if(w){pending.delete(m.id);m.error?w.reject(Error(m.error.message)):w.resolve(m.result)}};
const send=(method,params={})=>new Promise((resolve,reject)=>{pending.set(++id,{resolve,reject});ws.send(JSON.stringify({id,method,params}))});
async function run(expression){const r=await send("Runtime.evaluate",{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description??"Evaluation failed");return r.result.value;}
async function until(s){for(let i=0;i<80;i++){if(await run(s))return;await delay(100)}throw Error("Timed out: "+s)}
async function cap(name){await delay(200);const r=await send("Page.captureScreenshot",{format:"png",captureBeyondViewport:false});writeFileSync("design-qa/"+name+".png",Buffer.from(r.data,"base64"));}
async function address(value){await run('(()=>{const e=document.querySelector("#omnibox");e.focus();e.value='+JSON.stringify(value)+';e.dispatchEvent(new Event("input",{bubbles:true}));})()');await delay(200);await run('document.querySelector("#omnibox").dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",code:"Enter",bubbles:true,cancelable:true}))');}
async function menu(label) {
 await run("Array.from(document.querySelectorAll('button')).find(b=>b.getAttribute('aria-label')==='Меню').click()");
 await until("!!document.querySelector('.browser-menu')");
 await run("Array.from(document.querySelectorAll('.menu-item span')).find(e=>e.textContent==="+JSON.stringify(label)+").closest('button').click()");
}
async function settings(label) { await run("Array.from(document.querySelectorAll('.settings-nav-item')).find(b=>b.textContent.trim()==="+JSON.stringify(label)+").click()"); await until("document.querySelector('.settings-page-title')?.textContent.trim()==="+JSON.stringify(label)); }
try{
 await run("localStorage.setItem('altro.theme','dark'); localStorage.setItem('altro.tabPosition','top'); localStorage.setItem('altro.tabShape','attached')"); await send("Page.reload");
 await delay(500);
 await send("Emulation.setDeviceMetricsOverride",{width:1280,height:800,deviceScaleFactor:1,mobile:false});
 await until("!!document.querySelector('.newtab')");
 const chrome=await run("document.querySelector('.chrome').getBoundingClientRect().height");
 assert.equal(chrome,84,"native chrome geometry");
 console.log("PASS chrome 84px");
 assert.equal(await run("document.documentElement.dataset.theme"),"dark"); await cap("01-dark-newtab");
 const before=await run("document.querySelectorAll('.tab').length");
 await run("document.querySelector('.tab-add').click()");
 await until("document.querySelectorAll('.tab').length === "+(before+1));
 console.log("PASS new tab");
 await menu("Настройки");
 await until("!!document.querySelector('.settings-section')");
 await cap("02-dark-settings");
 assert.equal(await run("document.querySelectorAll('.shortcut-list').length"),0);
 await settings("Данные браузера");await cap("09-dark-data");
 await settings("Горячие клавиши");await until("!!document.querySelector('.shortcut-list')");await cap("10-dark-shortcuts");
 assert.equal(await run("document.querySelectorAll('.settings-section').length"),1);
 await settings("Поисковая система");await cap("11-dark-search");
 await settings("Внешний вид"); console.log("PASS categories and separate hotkeys");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.includes('Светлая')).click()");
 await until("document.documentElement.dataset.theme==='light'");
 assert.equal(await run("getComputedStyle(document.documentElement).colorScheme"),"light");
 await cap("03-light-settings");
 console.log("PASS theme changes");
 await run("document.querySelector('.tab-add').click()");
 await until("!!document.querySelector('.newtab')");
 await cap("04-light-newtab");
 assert.equal(await run("document.documentElement.scrollWidth <= innerWidth"),true);
 await run("Array.from(document.querySelectorAll('button')).find(b=>b.getAttribute('aria-label')==='Меню').click()");
 await until("!!document.querySelector('.browser-menu')");
 await cap("05-light-menu");
 console.log("PASS browser menu; no horizontal overflow");
 await run("document.querySelector('.menu-backdrop').click()");
 await menu("История");
 await until("!!document.querySelector('.chrome-page')");
 await cap("06-light-history");
 await menu("Загрузки");
 await until("!!document.querySelector('.chrome-page')");
 await cap("07-light-downloads");
 console.log("PASS history and downloads"); await menu("Настройки");await until("!!document.querySelector('.settings-section')"); await send("Emulation.setDeviceMetricsOverride",{width:720,height:520,deviceScaleFactor:1,mobile:false});await delay(200);assert.equal(await run("document.documentElement.scrollWidth <= innerWidth"),true);await settings("Данные браузера");await cap("08-compact-settings");console.log("PASS minimum viewport"); await run("window.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',code:'Delete',ctrlKey:true,shiftKey:true,bubbles:true,cancelable:true}))"); await until("document.querySelector('.settings-page-title')?.textContent.trim()==='Данные браузера'"); console.log("PASS Ctrl+Shift+Delete opens data category");

 await send("Emulation.setDeviceMetricsOverride",{width:1280,height:800,deviceScaleFactor:1,mobile:false});
 await settings("Внешний вид");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.includes('Тёмная')).click()");
 await until("document.documentElement.dataset.theme==='dark'");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.trim()==='Слитные').click()");
 await cap("12-gray-attached");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.trim()==='Облачные').click()");
 await until("document.querySelector('.app').dataset.tabShape==='floating'");
 await cap("13-gray-floating");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.trim()==='Слева').click()");
 await until("!!document.querySelector('.tab-sidebar [aria-orientation=vertical]')");
 assert.equal(await run("document.querySelector('.tab-sidebar').getBoundingClientRect().width"),224);
 assert.equal(await run("document.querySelector('.workspace-content').getBoundingClientRect().x"),224);
 assert.equal(await run("document.querySelector('.tabbar .tabstrip')===null"),true);
 await cap("14-gray-vertical-settings");
 await run("document.querySelector('.tab-sidebar .tab-add').click()");
 await until("!!document.querySelector('.newtab')");
 assert.equal(await run("getComputedStyle(document.querySelector('.newtab')).backgroundImage"),"none");
 assert.equal(await run("getComputedStyle(document.querySelector('.newtab')).backgroundColor"),"rgb(23, 25, 28)");
 await cap("15-gray-vertical-home");
 console.log("PASS gray flat background and left 224px sidebar");
 // Move a unique tab by a real pointer sequence along the vertical axis.
 const rects=await run("Array.from(document.querySelectorAll('.tab-sidebar .tab')).map(e=>{const r=e.getBoundingClientRect();return {title:e.title,x:r.x+45,y:r.y+r.height/2}})");
 const idx=rects.findIndex(r=>r.title.startsWith("История"));
 assert(idx>0,"history testing tab");
 const dest=rects[idx-1],source=rects[idx];
 await send("Input.dispatchMouseEvent",{type:"mousePressed",x:source.x,y:source.y,button:"left",buttons:1,clickCount:1});
 await send("Input.dispatchMouseEvent",{type:"mouseMoved",x:dest.x,y:dest.y,button:"left",buttons:1});
 await delay(80);
 await send("Input.dispatchMouseEvent",{type:"mouseReleased",x:dest.x,y:dest.y,button:"left",buttons:0,clickCount:1});
 await until("Array.from(document.querySelectorAll('.tab-sidebar .tab'))["+ (idx-1) +"].title.startsWith('История')");
 console.log("PASS vertical tab drag");
 await menu("Настройки");await until("!!document.querySelector('.settings-page')");
 await settings("Внешний вид");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.trim()==='Слитные').click()");
 await until("document.querySelector('.app').dataset.tabShape==='attached'");
 await cap("16-gray-vertical-attached");
 await send("Page.reload");
 await until("!!document.querySelector('.tab-sidebar')");
 assert.equal(await run("document.querySelector('.app').dataset.tabShape"),"attached");
 console.log("PASS layout persisted after reload");
 await menu("Настройки");await until("!!document.querySelector('.settings-page')");await settings("Внешний вид");
 await run("Array.from(document.querySelectorAll('.segmented button')).find(e=>e.textContent.trim()==='Сверху').click()");
 await until("document.querySelector('.app').dataset.tabPosition==='top' && !document.querySelector('.tab-sidebar')");
 console.log("PASS returns to horizontal");
} finally{ws.close()}
