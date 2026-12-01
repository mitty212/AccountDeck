import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {mkdir,writeFile,readFile,readdir} from 'node:fs/promises';
import {once} from 'node:events';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const output=path.join(root,'qa/output','latency-'+Date.now());await mkdir(output,{recursive:true});const workspace=path.join(output,'workspace');
const html=`<!doctype html><title>Sync latency</title><style>button{margin:40px;width:200px;height:70px}</style><button id="click"><span>Click</span></button><script>window.times=[];window.hoverTimes=[];document.getElementById('click').addEventListener('click',e=>{if(e.isTrusted)times.push(Date.now())});document.getElementById('click').addEventListener('mouseover',e=>{if(e.isTrusted)hoverTimes.push(Date.now())});</script>`;
const server=createServer((req,res)=>{res.writeHead(200,{'Content-Type':'text/html','Cache-Control':'no-store'});res.end(html)});await new Promise(r=>server.listen(0,'127.0.0.1',r));const origin='http://127.0.0.1:'+server.address().port;
const delay=ms=>new Promise(r=>setTimeout(r,ms));const base=20000+Math.floor(Math.random()*9000);
const port=id=>base+(Number.parseInt(id.slice(0,8),16)%10000)+1;
const connections=[];let child;let observed=[];
async function connect(port,match){for(let i=0;i<150;i++){try{const list=await(await fetch('http://127.0.0.1:'+port+'/json/list')).json();const t=list.find(match);if(t){const ws=new WebSocket(t.webSocketDebuggerUrl);await new Promise((r,j)=>{ws.onopen=r;ws.onerror=j;});let seq=0;const pending=new Map();ws.onmessage=e=>{const m=JSON.parse(e.data);const p=pending.get(m.id);if(p){pending.delete(m.id);m.error?p.j(Error(m.error.message)):p.r(m.result);}};const call=(method,params={})=>new Promise((r,j)=>{const id=++seq;pending.set(id,{r,j});ws.send(JSON.stringify({id,method,params}));setTimeout(()=>{if(pending.delete(id))j(Error('CDP timeout '+method));},15000).unref();});const evalJS=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true,userGesture:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);return r.result.value;};const c={call,eval:evalJS,ws};connections.push(c);return c;}}catch{}await delay(100);}throw Error('Missing debugger page on port '+port);}
async function wait(c,expression){const deadline=Date.now()+12000;for(let i=0;i<120&&Date.now()<deadline;i++){try{if(await c.eval(expression))return;}catch{}await delay(80);}throw Error('Condition timeout: '+expression);}
async function mouse(c,selector,click=false){const p=await c.eval(`(()=>{const r=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return{x:r.left+r.width/2,y:r.top+r.height/2}})()`);await c.call('Input.dispatchMouseEvent',{type:'mouseMoved',...p});if(click){await c.call('Input.dispatchMouseEvent',{type:'mousePressed',...p,button:'left',clickCount:1});await c.call('Input.dispatchMouseEvent',{type:'mouseReleased',...p,button:'left',clickCount:1});}}
async function launch(){const env={...process.env,ACCOUNTDECK_QA_CDP_BASE:String(base)};delete env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;child=spawn(path.join(root,'target/release/accountdeck.exe'),['--data-dir',workspace],{windowsHide:true,env,stdio:'ignore'});return connect(base,t=>t.title==='AccountDeck');}
try{
 const shell=await launch();await wait(shell,'!!state.version');const version=await shell.eval('state.version');const ids=[];for(let i=0;i<4;i++){await shell.eval(`send({op:'add',name:'Latency ${i}',url:${JSON.stringify(origin+'/fixture?i=')}+${i}})`);await wait(shell,'state.accounts.length==='+ (i+1));ids.push(await shell.eval('state.active'));}
 const pages=[];for(const id of ids){const c=await connect(port(id),t=>t.url.startsWith(origin));await wait(c,'Array.isArray(window.times)');pages.push(c)}
 await shell.eval(`send({op:'switch',id:${JSON.stringify(ids[0])}})`);await wait(shell,'state.active==='+JSON.stringify(ids[0]));await shell.eval('send({op:"sync_start",targets:state.sync_candidates.filter(t=>t.profile!==state.active).map(t=>t.id)})');await wait(shell,'state.sync_ready===true');
 for(let i=0;i<30;i++){await mouse(pages[0],'#click',true);await delay(35)}for(const c of pages)await wait(c,'times.length===30');
 const times=await Promise.all(pages.map(c=>c.eval('times')));const values=times.slice(1).flatMap(t=>t.map((v,i)=>v-times[0][i])).sort((a,b)=>a-b);const stats={medianMs:values[Math.floor(values.length*.5)],p95Ms:values[Math.floor(values.length*.95)],maxMs:values.at(-1)};
 assert(values.length===90);assert(stats.p95Ms<2000,'Sync exceeded practical latency bound');
 const exit=once(child,'exit');await shell.eval('send({op:"quit"})');await exit;const result={passed:true,version,profiles:4,clicksPerTarget:30,stats,output};await writeFile(path.join(output,'summary.json'),JSON.stringify(result,null,2));console.log(JSON.stringify(result));
}finally{for(const c of connections)c.ws.close();if(child&&child.exitCode===null)child.kill();server.close()}
