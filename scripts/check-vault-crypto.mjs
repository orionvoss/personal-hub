// Focused crypto boundary checks using the same browser module and standard Web Crypto.
import assert from "node:assert/strict";
import {hkdfSync,webcrypto} from "node:crypto";
import {deriveLoginKeys,deriveVaultKey} from "../web/shared/hub-key.js";
import {pathToFileURL} from "node:url";
import {readFile} from "node:fs/promises";
import {Script,createContext} from "node:vm";
async function checkLateCipherPersistence(vault,header,material){
  const nodes=new Map(),handlers=new Map();
  function element(tag){return{tag,value:"",type:"text",open:false,dataset:{},children:[],textContent:"",disabled:false,
    classList:{toggle(){}},addEventListener(name,fn){handlers.set(this,name+"");this.events??={};this.events[name]=fn;},
    append(...items){this.children.push(...items);},replaceChildren(...items){this.children=items;},querySelectorAll(){return[];},
    setAttribute(){},showModal(){this.open=true;},close(){this.open=false;},focus(){}};}
  const $=(id)=>{if(!nodes.has(id))nodes.set(id,element(id));return nodes.get(id);};
  const on=(id,type,fn)=>handlers.set(id+":"+type,fn);
  const own={clientId:"mock-client",state:new Map([["vault:vault-header",{id:"vault-header",kind:"header",version:1,deleted:false,data:header}]]),syncIncomplete:false,offline:true};
  let saved={client:{id:own.clientId},drafts:[]},entries,epoch=0,key=await vault.unlockVault(material,header),ready,release;
  const entered=new Promise((resolve)=>{ready=resolve;}),blocked=new Promise((resolve)=>{release=resolve;});
  const secrets={get unlocked(){return!!key;},get key(){return key;},header:{data:header},entries:new Map(),
    ticket(){return{epoch};},valid(token){return token.epoch===epoch&&!!key;},assert(token){if(!this.valid(token))throw new Error("locked");}};
  const {createCipherDrafts}=await import(new URL("../web/vault/drafts.js",import.meta.url));
  const io={session:own,access:{load:async()=>saved,updateState:async(change)=>{saved=structuredClone(change(saved));return saved;}},lock(){entries?.controls();}};
  const scope=createContext({$,node:(tag,text,className)=>Object.assign(element(tag),{textContent:text,className:className||""}),on,notice(){},show(error){throw error;},
    structuredClone,crypto:webcrypto,setTimeout,clearTimeout,Date,URL,console,navigator:{},confirm:()=>true,...vault,
    encryptItem:async(...args)=>{const encrypted=await vault.encryptItem(...args);ready();await blocked;return encrypted;}});
  // Execute the actual extracted helpers in dependency order with the same DOM and crypto boundary.
  for(const name of ["entry-form","entry-lists","entries"]){
    const source=await readFile(new URL("../web/vault/"+name+".js",import.meta.url),"utf8");
    const body=source.replace(/^import\s+(?:[^;]*?\s+from\s+)?["'][^"'\r\n]+["'];[ \t]*\r?$/gm,"").replace(/^export /gm,"");
    new Script(body,{filename:"vault/"+name+".js"}).runInContext(scope);
  }
  new Script("globalThis.create=createEntries;").runInContext(scope);
  entries=scope.create({io,secrets,drafts:createCipherDrafts(io)});
  await handlers.get("new-entry:click")({currentTarget:$("new-entry")});$("entry-title").value="尚未保存的模拟标题";$("entry-password").value="never-persist-plain";
  $("entry-form").events.input();const saving=handlers.get("save-cipher-draft:click")();await entered;
  epoch++;key=null;entries.reset();release();await saving;
  assert.equal(saved.drafts.length,0);assert.equal($("entry-title").value,"");assert.equal($("entry-password").value,"");
  assert.equal($("entry-dialog").open,false);
}
async function checkHandoff(key){
  const self={}, port={};
  let now=0;
  const source=await readFile(new URL("../web/shared/vault-handoff.js",import.meta.url),"utf8");
  new Script(source).runInNewContext({self,Date:{now:()=>now},setTimeout:()=>1,clearTimeout(){}});
  self.onconnect({ports:[port]});
  const offer=()=>port.onmessage({data:{type:"offer",session:"a",key,expires:10}});
  function take(session){
    let received;
    port.onmessage({data:{type:"take",session},ports:[{postMessage(value){received=value;}}]});
    return received;
  }
  offer();
  assert.equal(take("b"),null);
  assert.equal(take("a"),key);
  assert.equal(take("a"),null);
  offer();port.onmessage({data:{type:"clear"}});
  assert.equal(take("a"),null);
  offer();now=10; // Browser timers may be suspended.
  assert.equal(take("a"),null);
}
export async function checkVaultCrypto(){
if(!globalThis.crypto)globalThis.crypto=webcrypto;
const base=new URL("../web/vault/crypto.js",import.meta.url);
const vault=await import(base.href);
const sample={format:1,title:"模拟密码条目",username:"mock-user",password:"only-a-fixture-secret",url:"https://example.invalid/login",note:"模拟备注",tags:["测试"],links:[{kind:"todo",id:"mock-todo"}]};
const root="phubk2_"+"01".repeat(32);
const {authKey,vaultKey:material}=await deriveLoginKeys(root);
const expected=(purpose)=>Buffer.from(hkdfSync("sha256",root,"","personal-hub/"+purpose+"/v1",32));
assert.equal(authKey,"phuba1_"+expected("auth").toString("hex"));
assert.equal(material.extractable,false);
assert.deepEqual(material.usages,["deriveKey"]);
await checkHandoff(material);
await assert.rejects(()=>deriveVaultKey(authKey));
await assert.rejects(()=>deriveLoginKeys("phubk1_"+root.slice(7)));
const header=await vault.initializeVault(material);
const reference=await webcrypto.subtle.importKey("raw",expected("vault"),"PBKDF2",false,["deriveKey"]);
await vault.unlockVault(reference,header);
const authOnly=await webcrypto.subtle.importKey("raw",expected("auth"),"PBKDF2",false,["deriveKey"]);
await assert.rejects(()=>vault.unlockVault(authOnly,header));
const key=await vault.unlockVault(material,header);
assert.equal(key.extractable,false);
const wrong=await deriveVaultKey("phubk2_"+"02".repeat(32));
await assert.rejects(()=>vault.unlockVault(wrong,header));
const cipher=await vault.encryptItem(key,header,"mock-entry",sample);
assert.deepEqual(await vault.decryptItem(key,header,"mock-entry",cipher),sample);
assert.ok(!JSON.stringify({header,cipher}).includes(sample.password));
await assert.rejects(()=>vault.decryptItem(key,header,"different-entry",cipher));
for(const field of ["ciphertext","iv"]){
  const altered=structuredClone(cipher),bytes=vault.base64ToBytes(altered[field],field==="iv"?12:17,field==="iv"?12:65552);
  bytes[0]^=1;altered[field]=vault.bytesToBase64(bytes);await assert.rejects(()=>vault.decryptItem(key,header,"mock-entry",altered));
}
await assert.rejects(()=>vault.decryptItem(key,header,"mock-entry",{...cipher,revision_id:"other-revision"}));
const wrapTampered=structuredClone(header),wrapped=vault.base64ToBytes(wrapTampered.wrap.ciphertext,48);wrapped[47]^=1;
wrapTampered.wrap.ciphertext=vault.bytesToBase64(wrapped);await assert.rejects(()=>vault.unlockVault(material,wrapTampered));
const reopened=await vault.unlockVault(await deriveVaultKey(root),header);
assert.deepEqual(await vault.decryptItem(reopened,header,"mock-entry",cipher),sample);
const future=await vault.encryptItem(reopened,header,"mock-entry",{...sample,note:"新修订"});
assert.throws(()=>vault.validateHeader({...header,kdf:{...header.kdf,iterations:1}}));
assert.throws(()=>vault.validatePlain({...sample,url:"javascript:alert(1)"}));
assert.throws(()=>vault.validatePlain({...sample,note:"a".repeat(65536)}));
assert.throws(()=>vault.base64ToBytes("AB==",1));
assert.equal(vault.generatePassword().length,24);assert.match(vault.generatePassword(128,"ab"),/^[ab]{128}$/);
await checkLateCipherPersistence(vault,header,material);
const oldDocument=globalThis.document,oldWindow=globalThis.window,oldInterval=globalThis.setInterval;
const documentEvents=new Map(),windowEvents=new Map(),originalNow=Date.now;let now=originalNow();
globalThis.document={hidden:false,addEventListener(name,listener){documentEvents.set(name,listener);}};
globalThis.window={addEventListener(name,listener){windowEvents.set(name,listener);}};globalThis.setInterval=()=>0;Date.now=()=>now;
try{
  const {createSecrets}=await import(new URL("../web/vault/secrets.js",import.meta.url));
  const snapshot={id:"vault-header",kind:"header",version:1,deleted:false,data:header};
  const io={session:{state:new Map([["vault:vault-header",snapshot]])}};
  let cleared=0,grace=0;
  const secrets=createSecrets(io,{cleared(){cleared++;},changed(){},hiddenGrace:()=>grace,show(error){throw error;}});
  const pendingUnlock=secrets.unlock(material);secrets.lock();
  await assert.rejects(()=>pendingUnlock);assert.equal(secrets.unlocked,false);assert.equal(secrets.key,null);
  const changedHeadUnlock=secrets.unlock(material);
  io.session.state.set("vault:vault-header",{...snapshot,version:2});
  await assert.rejects(()=>changedHeadUnlock);assert.equal(secrets.unlocked,false);
  io.session.state.set("vault:mock-entry",{kind:"item",id:"mock-entry",version:1,deleted:false,data:cipher});
  await secrets.unlock(material);assert.equal(secrets.unlocked,true);
  const decrypted=secrets.entries.get("mock-entry").plain;
  await secrets.reload();assert.equal(secrets.entries.get("mock-entry").plain,decrypted);
  io.session.state.set("vault:mock-entry",{kind:"item",id:"mock-entry",version:2,deleted:false,data:future});
  await secrets.reload();assert.equal(secrets.entries.get("mock-entry").plain.note,"新修订");
  io.session.state.set("vault:mock-entry",{kind:"item",id:"mock-entry",version:3,deleted:true,data:null});
  await secrets.reload();assert.equal(secrets.entries.size,0);

  const visibility=documentEvents.get("visibilitychange");
  document.hidden=true;visibility();assert.equal(secrets.unlocked,false);
  document.hidden=false;visibility();
  grace=15;await secrets.unlock(material);
  const token=secrets.ticket();
  document.hidden=true;visibility();assert.equal(secrets.unlocked,true);assert.equal(secrets.valid(token),false);
  now+=5000;document.hidden=false;visibility();assert.equal(secrets.unlocked,true);
  io.session.state.set("vault:vault-header",{...snapshot,version:3});secrets.snapshotsChanged(io.session);
  assert.equal(secrets.key,null);assert.ok(cleared>=2);
  await secrets.unlock(material);
  document.hidden=true;visibility();now+=16000;
  document.hidden=false;visibility();assert.equal(secrets.unlocked,false);

  let noHideGrace=null,idleMinutes=15;
  const relaxed=createSecrets(io,{cleared(){},changed(){},hiddenGrace:()=>noHideGrace,idleMinutes:()=>idleMinutes,show(error){throw error;}});
  const relaxedVisibility=documentEvents.get("visibilitychange");
  await relaxed.unlock(material);
  const relaxedToken=relaxed.ticket();
  document.hidden=true;relaxedVisibility();
  assert.equal(relaxed.unlocked,true);assert.equal(relaxed.valid(relaxedToken),true);
  now+=10*60000;document.hidden=false;relaxedVisibility();assert.equal(relaxed.unlocked,true);
  idleMinutes=5;relaxed.touch();
  now+=4*60000;assert.equal(relaxed.unlocked,true);
  document.hidden=true;relaxedVisibility();now+=2*60000;
  document.hidden=false;relaxedVisibility();assert.equal(relaxed.unlocked,false);

  await relaxed.unlock(material);
  document.hidden=true;relaxedVisibility();
  io.session.state.set("vault:vault-header",{...snapshot,version:4});
  document.hidden=false;relaxedVisibility();assert.equal(relaxed.unlocked,false);

  await relaxed.unlock(material);assert.equal(relaxed.unlocked,true);
  windowEvents.get("pagehide")();assert.equal(relaxed.unlocked,false);
}finally{globalThis.document=oldDocument;globalThis.window=oldWindow;globalThis.setInterval=oldInterval;Date.now=originalNow;}
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  await checkVaultCrypto();console.log("vault-crypto=passed; wrong keys, tampering, AAD, HKDF separation, plaintext schema, generator and late-unlock guards");
}
