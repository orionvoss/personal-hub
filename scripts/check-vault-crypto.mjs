// Focused crypto boundary checks using the same browser module and standard Web Crypto.
import assert from "node:assert/strict";
import {webcrypto} from "node:crypto";
import {pathToFileURL} from "node:url";
import {readFile} from "node:fs/promises";
import {Script,createContext} from "node:vm";
async function checkLateCipherPersistence(vault,header){
  const nodes=new Map(),handlers=new Map();
  function element(tag){return{tag,value:"",type:"text",open:false,dataset:{},children:[],textContent:"",disabled:false,
    classList:{toggle(){}},addEventListener(name,fn){handlers.set(this,name+"");this.events??={};this.events[name]=fn;},
    append(...items){this.children.push(...items);},replaceChildren(...items){this.children=items;},querySelectorAll(){return[];},
    setAttribute(){},showModal(){this.open=true;},close(){this.open=false;},focus(){}};}
  const $=(id)=>{if(!nodes.has(id))nodes.set(id,element(id));return nodes.get(id);};
  const on=(id,type,fn)=>handlers.set(id+":"+type,fn);
  const own={clientId:"mock-client",state:new Map([["vault:vault-header",{id:"vault-header",kind:"header",version:1,deleted:false,data:header}]]),syncIncomplete:false,offline:true};
  let saved={client:{id:own.clientId},drafts:[]},entries,epoch=0,key=await vault.unlockVault("独立模拟主密码 1",header),ready,release;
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
export async function checkVaultCrypto(){
if(!globalThis.crypto)globalThis.crypto=webcrypto;
const base=new URL("../web/vault/crypto.js",import.meta.url);
const vault=await import(base.href);
const sample={format:1,title:"模拟密码条目",username:"mock-user",password:"only-a-fixture-secret",url:"https://example.invalid/login",note:"模拟备注",tags:["测试"],links:[{kind:"todo",id:"mock-todo"}]};
const header=await vault.initializeVault("独立模拟主密码 1");
const key=await vault.unlockVault("独立模拟主密码 1",header);
assert.equal(key.extractable,false);
await assert.rejects(()=>vault.unlockVault("错误主密码",header));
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
wrapTampered.wrap.ciphertext=vault.bytesToBase64(wrapped);await assert.rejects(()=>vault.unlockVault("独立模拟主密码 1",wrapTampered));
const changed=await vault.rewrapVault("独立模拟主密码 1","独立模拟主密码 2",header);
assert.equal(changed.vault_id,header.vault_id);assert.equal(changed.key_id,header.key_id);
assert.notEqual(changed.kdf.salt,header.kdf.salt);assert.notEqual(changed.wrap.iv,header.wrap.iv);
await assert.rejects(()=>vault.unlockVault("独立模拟主密码 1",changed));
const changedKey=await vault.unlockVault("独立模拟主密码 2",changed);
assert.deepEqual(await vault.decryptItem(changedKey,changed,"mock-entry",cipher),sample);
// Rewrapping is not DEK rotation: the retained old key can decrypt future envelopes.
const future=await vault.encryptItem(changedKey,changed,"mock-entry",{...sample,note:"新修订"});
assert.equal((await vault.decryptItem(key,header,"mock-entry",future)).note,"新修订");
assert.throws(()=>vault.validateHeader({...header,kdf:{...header.kdf,iterations:1}}));
assert.throws(()=>vault.validatePlain({...sample,url:"javascript:alert(1)"}));
assert.throws(()=>vault.validatePlain({...sample,note:"a".repeat(65536)}));
assert.throws(()=>vault.base64ToBytes("AB==",1));
assert.equal(vault.generatePassword().length,24);assert.match(vault.generatePassword(128,"ab"),/^[ab]{128}$/);
await checkLateCipherPersistence(vault,header);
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
  const pendingUnlock=secrets.unlock("独立模拟主密码 1");secrets.lock();
  await assert.rejects(()=>pendingUnlock);assert.equal(secrets.unlocked,false);assert.equal(secrets.key,null);
  const changedHeadUnlock=secrets.unlock("独立模拟主密码 1");
  io.session.state.set("vault:vault-header",{...snapshot,version:2});
  await assert.rejects(()=>changedHeadUnlock);assert.equal(secrets.unlocked,false);
  io.session.state.set("vault:mock-entry",{kind:"item",id:"mock-entry",version:1,deleted:false,data:cipher});
  await secrets.unlock("独立模拟主密码 1");assert.equal(secrets.unlocked,true);
  const decrypted=secrets.entries.get("mock-entry").plain;
  await secrets.reload();assert.equal(secrets.entries.get("mock-entry").plain,decrypted);
  io.session.state.set("vault:mock-entry",{kind:"item",id:"mock-entry",version:2,deleted:false,data:future});
  await secrets.reload();assert.equal(secrets.entries.get("mock-entry").plain.note,"新修订");
  io.session.state.set("vault:mock-entry",{kind:"item",id:"mock-entry",version:3,deleted:true,data:null});
  await secrets.reload();assert.equal(secrets.entries.size,0);

  const visibility=documentEvents.get("visibilitychange");
  document.hidden=true;visibility();assert.equal(secrets.unlocked,false);
  document.hidden=false;visibility();
  grace=15;await secrets.unlock("独立模拟主密码 1");
  const token=secrets.ticket();
  document.hidden=true;visibility();assert.equal(secrets.unlocked,true);assert.equal(secrets.valid(token),false);
  now+=5000;document.hidden=false;visibility();assert.equal(secrets.unlocked,true);
  io.session.state.set("vault:vault-header",{...snapshot,version:3});secrets.snapshotsChanged(io.session);
  assert.equal(secrets.key,null);assert.ok(cleared>=2);
  await secrets.unlock("独立模拟主密码 1");
  document.hidden=true;visibility();now+=16000;
  document.hidden=false;visibility();assert.equal(secrets.unlocked,false);

  let noHideGrace=null,idleMinutes=15;
  const relaxed=createSecrets(io,{cleared(){},changed(){},hiddenGrace:()=>noHideGrace,idleMinutes:()=>idleMinutes,show(error){throw error;}});
  const relaxedVisibility=documentEvents.get("visibilitychange");
  await relaxed.unlock("独立模拟主密码 1");
  const relaxedToken=relaxed.ticket();
  document.hidden=true;relaxedVisibility();
  assert.equal(relaxed.unlocked,true);assert.equal(relaxed.valid(relaxedToken),true);
  now+=10*60000;document.hidden=false;relaxedVisibility();assert.equal(relaxed.unlocked,true);
  idleMinutes=5;relaxed.touch();
  now+=4*60000;assert.equal(relaxed.unlocked,true);
  document.hidden=true;relaxedVisibility();now+=2*60000;
  document.hidden=false;relaxedVisibility();assert.equal(relaxed.unlocked,false);

  await relaxed.unlock("独立模拟主密码 1");
  document.hidden=true;relaxedVisibility();
  io.session.state.set("vault:vault-header",{...snapshot,version:4});
  document.hidden=false;relaxedVisibility();assert.equal(relaxed.unlocked,false);

  await relaxed.unlock("独立模拟主密码 1");assert.equal(relaxed.unlocked,true);
  windowEvents.get("pagehide")();assert.equal(relaxed.unlocked,false);
}finally{globalThis.document=oldDocument;globalThis.window=oldWindow;globalThis.setInterval=oldInterval;Date.now=originalNow;}
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  await checkVaultCrypto();console.log("vault-crypto=passed; wrong keys, tampering, AAD, envelope rewrap, plaintext schema, generator and late-unlock guards");
}
