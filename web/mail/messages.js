import {$,node} from "/assets/shared/dom.js";
import {offlineChanged} from "/assets/shared/offline.js";
import {objects,current,validateMail,validLocal} from "./snapshot.js";
import {on,show,status,failure} from "./session.js";
import {createReferenceList,createReferencePicker} from "/assets/shared/references.js";
export function htmlText(html){
  const template=document.createElement("template");template.innerHTML=html;
  template.content.querySelectorAll("script,style,template,head,noscript,form,iframe,object,embed,svg,math,link,meta,base").forEach((n)=>n.remove());
  template.content.querySelectorAll("img").forEach((n)=>n.replaceWith(document.createTextNode(n.getAttribute("alt")||"")));
  template.content.querySelectorAll("br").forEach((n)=>n.replaceWith(document.createTextNode("\n")));
  template.content.querySelectorAll("p,div,li,tr,section,article,h1,h2,h3,h4,blockquote,pre").forEach((n)=>{n.before(document.createTextNode("\n"));n.after(document.createTextNode("\n"));});
  return(template.content.textContent||"").replace(/\n[\t ]*\n(?:[\t ]*\n)+/g,"\n\n").trim();
}
export function tags(value){return[...new Set(value.split(",").map((v)=>v.trim()).filter(Boolean))];}
export function links(value){return value.split("\n").map((v)=>v.trim()).filter(Boolean).map((v)=>{const[kind,id,...rest]=v.split(":");if(rest.length)throw new Error("关联格式为类型:ID，每行一项。");return{kind,id};});}
export function createMessages({io,accountLabel,queue,compose}){
  let serial=0,selectedAccount="",next=null,detail=null,localEditor=null;
  const linksList=node("ul");$("message-detail").append(node("h3","关联"),linksList);const references=createReferenceList({io,container:linksList}),picker=createReferencePicker({io,target:$("local-links")});
  function reset(){serial++;next=null;detail=null;localEditor=null;$("local-links").value="";references.reset();picker.reset();$("messages").replaceChildren();$("message-detail").hidden=true;$("message-body").textContent="";$("attachments").replaceChildren();$("message-subject").textContent="";$("message-source").textContent="";$("message-addresses").textContent="";$("message-completeness").textContent="";$("local-dialog").close();}
  function controls(){const available=io.available?.();for(const id of ["apply-search","more-messages","filter-account","filter-folder","filter-read","filter-archive","filter-tag","query"])$(id).disabled=!available;$("more-messages").hidden=!next;
    const online=io.online?.(),account=detail?current(io,detail.mail.data.account_id):null,graph=account?.data.provider==="graph";
    for(const id of ["reply","forward","edit-local"])$(id).disabled=!available||!detail;
    $("reply-all").hidden=!graph;$("reply-all").disabled=!available||!detail;
    $("mark-unread").hidden=!graph;$("move-row").hidden=!graph;
    for(const id of ["mark-read","mark-unread","move-message","move-folder","delete-message"])$(id).disabled=!online||!detail||detail.mail.data.remote_missing;
    $("attachments").querySelectorAll("button").forEach((b)=>b.disabled=!online);$("download-html").disabled=!detail?.content.html;$("download-mime").disabled=!online||!detail?.mail.data.mime;
    $("save-local").disabled=!available||!localEditor;for(const id of ["local-tags","local-archived","local-links"])$(id).disabled=!available||!localEditor;$("local-close").disabled=!!io.preparing;picker.controls();}
  function filters(){return{account_id:$("filter-account").value,folder_id:$("filter-folder").value,q:$("query").value.trim(),tag:$("filter-tag").value.trim(),archived:$("filter-archive").value,is_read:$("filter-read").value};}
  function renderAccounts(){const select=$("filter-account"),old=selectedAccount;select.replaceChildren(new Option("所有邮箱",""));for(const a of objects(io,"account"))select.append(new Option(a.data.label+(a.data.address?" · "+a.data.address:""),a.id));select.value=old;selectedAccount=select.value;renderFolders();}
  function renderFolders(){const select=$("filter-folder"),old=select.value;select.replaceChildren(new Option("全部文件夹",""));const account=$("filter-account").value;
    const folders=objects(io,"folder").filter((f)=>!f.data.remote_missing&&(!account||f.data.account_id===account)),byRemote=new Map(folders.map((f)=>[f.data.account_id+":"+f.data.remote_id,f]));
    for(const f of folders){let parent=f.data.parent_remote_id,depth=0,seen=new Set();while(parent&&depth<12&&!seen.has(parent)){seen.add(parent);depth++;parent=byRemote.get(f.data.account_id+":"+parent)?.data.parent_remote_id;}
      select.append(new Option((account?"":accountLabel(f.data.account_id)+" / ")+"　".repeat(depth)+f.data.display_name,f.id));}select.value=old;if(!select.value)select.value="";}
  async function select(accountId){selectedAccount=accountId;$("filter-account").value=accountId;renderFolders();await load();}
  async function cached(){const own=io.session,saved=await io.access.load();if(own!==io.session||saved.client?.id!==own.clientId)throw failure("cancelled");return(saved.mailDetails||[]).filter((e)=>e.generation===own.generation);}
  async function offlineList(after){const f=filters(),cache=await cached();let rows=objects(io,"message").filter((s)=>!f.account_id||s.data.account_id===f.account_id).filter((s)=>!f.folder_id||s.data.folder_ids.includes(f.folder_id)).filter((s)=>!f.tag||s.data.local.tags.includes(f.tag)).filter((s)=>f.archived===""||s.data.local.archived===(f.archived==="true")).filter((s)=>f.is_read===""||s.data.is_read===(f.is_read==="true"));
    if(f.q){const q=f.q.toLocaleLowerCase();rows=rows.filter((s)=>{const c=cache.find((v)=>v.id===s.id&&v.version===s.version),d=s.data;return[d.subject,d.from?.address,...d.to.map((a)=>a.address),...d.local.tags,c?.content.text,c?.content.html?htmlText(c.content.html):null].filter(Boolean).some((v)=>v.toLocaleLowerCase().includes(q));});}
    rows=rows.sort((a,b)=>a.id<b.id?-1:a.id>b.id?1:0).filter((s)=>!after||s.id>after);return{items:rows.slice(0,25),has_more:rows.length>25,next_after:rows.length>25?rows[24].id:null};}
  async function load(more=false){if(!io.session||io.pending)return;const own=io.session,ticket=++serial,after=more?next:null;let response;
    if(own.offline)response=await offlineList(after);else{const q=new URLSearchParams();for(const[k,v]of Object.entries(filters()))if(v!=="")q.set(k,v);q.set("limit","25");if(after)q.set("after",after);
      try{response=await io.api("/mail/messages?"+q);}catch(error){if(error.code!=="network")throw error;offlineChanged(own,true);response=await offlineList(after);}}
    if(own!==io.session||ticket!==serial)return;if(!Array.isArray(response.items))throw failure("invalid_mail_list");if(!more)$("messages").replaceChildren();
    for(const s of response.items){validateMail(s);const d=s.data,row=node("li"),button=node("button",d.subject||"（无主题）");button.onclick=()=>open(s).catch(show);row.append(button,node("span",accountLabel(d.account_id)+" · "+(d.from?.address||"未知发件人")+" · "+(d.received_at||d.sent_at||"时间未知")),node("small",[d.is_read?"已读":"未读",d.remote_missing?"原邮箱已不存在":"",d.content_complete?"内容已保存":"内容不完整",d.local.archived?"Hub 已归档":"",d.local.tags.join(" · ")].filter(Boolean).join(" · ")));$("messages").append(row);}
    if(!$("messages").children.length)$("messages").append(node("li","没有匹配的邮件。"));next=response.has_more?response.next_after:null;$("list-status").textContent=own.offline?"离线结果：摘要与已缓存正文；未缓存正文不参与本机搜索。":"搜索已同步到 Hub 的主题、地址、文本与标签；列表按稳定 ID 分页。";controls();}
  async function content(snapshot){const own=io.session;if(!own)throw failure("cancelled");const local=async()=>{const hit=(await cached()).find((e)=>e.id===snapshot.id&&e.version===snapshot.version);if(!hit)throw failure("mail_content_not_cached");return{mail:snapshot,content:structuredClone(hit.content)};};
    if(own.offline)return local();let result;try{result=await io.api("/mail/messages/"+snapshot.id+"/content");}catch(error){if(error.code!=="network")throw error;offlineChanged(own,true);return local();}
    if(own!==io.session)throw failure("cancelled");validateMail(result.mail);if(result.mail.id!==snapshot.id||typeof result.content?.text!=="string"||typeof result.content?.html!=="string")throw failure("invalid_mail_content");
    const bytes=new TextEncoder().encode(JSON.stringify(result.content)).length;if(bytes<=8388608){const value={id:snapshot.id,version:result.mail.version,generation:own.generation,content:result.content,bytes};
      await io.access.updateState((saved)=>{if(own!==io.session||saved.generation!==own.generation)throw failure("cancelled");const all=(saved.mailDetails||[]).filter((e)=>e.id!==snapshot.id&&e.generation===own.generation).concat(value);let total=all.reduce((n,e)=>n+e.bytes,0);while(all.length>20||total>8388608)total-=all.shift().bytes;return{...saved,mailDetails:all};},own.clientId);}
    else status("此正文超过本机 8 MiB 缓存上限，仅在线展示，未截断服务器内容。",true);return result;}
  async function open(snapshot){if(!io.session)return;const own=io.session,ticket=++serial;let result;try{result=await content(snapshot);}catch(error){if(error.code!=="mail_content_not_cached")throw error;result={mail:snapshot,content:{text:"此版本正文未缓存，请联网读取。",html:""}};}
    if(own!==io.session||ticket!==serial)return;detail=result;renderDetail();}
  function renderDetail(){if(!detail)return;const d=detail.mail.data;$("message-detail").hidden=false;$("message-subject").textContent=d.subject||"（无主题）";$("message-source").textContent=accountLabel(d.account_id)+" · Hub ID "+detail.mail.id+" · 原邮箱 ID "+d.remote_id+" · 版本 "+detail.mail.version;
    $("message-addresses").textContent="发件人："+(d.from?.address||"未知")+"\n收件人："+d.to.map((a)=>a.address).join(", ")+(d.cc.length?"\n抄送："+d.cc.map((a)=>a.address).join(", "):"");
    $("message-body").textContent=detail.content.text||htmlText(detail.content.html)||"（空正文）";$("message-completeness").textContent=(d.content_complete?"源 API 可取得内容已保存。":"内容尚不完整："+(d.content_error||"仍有内容或附件待取得"))+(!d.mime?" 此来源没有已保存的原始 MIME。":" 已保存原始 MIME。")+(detail.content.html&&!detail.content.text?" 正文由原 HTML 转为纯文本，外部资源未加载。":"");
    const files=$("attachments");files.replaceChildren();for(const a of d.attachments){const row=node("li",a.name+" · "+a.byte_length+" 字节 · "+(a.complete?a.reference_url?"外部引用，未保存文件字节":"已保存":"内容未完整保存"));if(a.blob){const b=node("button","下载附件");b.onclick=()=>download(a.blob,a.name).catch(show);row.append(b);}if(a.reference_url){const link=node("a","打开外部引用");link.href=a.reference_url;link.target="_blank";link.rel="noopener noreferrer";row.append(link);}files.append(row);}
    references.render(d.local.links);const select=$("move-folder");select.replaceChildren();for(const folder of objects(io,"folder").filter((f)=>!f.data.remote_missing&&f.data.account_id===d.account_id))select.append(new Option(folder.data.display_name,folder.id));controls();}
  function saveFile(blob,name){const anchor=document.createElement("a"),url=URL.createObjectURL(blob);anchor.href=url;anchor.download=(name||"attachment").replace(/[\\/\u0000-\u001f]/g,"_");anchor.click();setTimeout(()=>URL.revokeObjectURL(url),1000);}
  async function download(hash,name){const own=io.session,r=await io.binary("/mail/blobs/"+hash),blob=await r.blob();if(own!==io.session)return;saveFile(blob,name);}
  async function remoteAction(type){if(!io.online()||!detail)return;const s=detail.mail,d=s.data;if(type==="delete"&&!confirm("从原邮箱删除此邮件？Hub 会保留来源与已取得内容，操作结果请核对。"))return;
    await queue(d.account_id,{type:type==="read"||type==="unread"?"set_read":type,message_id:s.id,source_version:s.version,...(type==="read"||type==="unread"?{is_read:type==="read"}:{}),...(type==="move"?{folder_id:$("move-folder").value}:{})});}
  function installLocal(snapshot,form,id){localEditor={snapshot:structuredClone(snapshot),id:id||crypto.randomUUID()};$("local-tags").value=form?.tags??snapshot.data.local.tags.join(", ");$("local-archived").checked=form?.archived??snapshot.data.local.archived;$("local-links").value=form?.links??snapshot.data.local.links.map((v)=>v.kind+":"+v.id).join("\n");$("local-base").textContent="原版本 "+snapshot.version+"；只更新 Hub 整理，不移动原邮箱。";$("local-dialog").showModal();io.drafts.begin("mail-local");controls();}
  function captureLocal(){return localEditor?{id:localEditor.id,entityId:localEditor.snapshot.id,snapshot:localEditor.snapshot,form:{tags:$("local-tags").value,archived:$("local-archived").checked,links:$("local-links").value}}:null;}
  async function saveLocal(event){event.preventDefault();if(!io.available()||!localEditor)return;const editing=localEditor,own=io.session;
    const local={tags:tags($("local-tags").value),archived:$("local-archived").checked,links:links($("local-links").value)};if(!validLocal(local))throw new Error("标签或关联格式无效。");io.preparing=true;io.lock();let draft;
    try{draft=await io.drafts.saveCurrent("mail-local");}finally{if(own===io.session){io.preparing=false;io.lock();}}if(own!==io.session||localEditor!==editing)return;if(own.offline){status("本机整理草稿已保留，未提交。");return;}
    const result=await io.command(editing.snapshot.id,editing.snapshot.version,{type:"annotate",local},{draftId:draft.id,draftRevision:draft.revision});if(result&&own===io.session){localEditor=null;$("local-dialog").close();}}
  function mountDrafts(){io.drafts.register("mail-local",{capture:captureLocal,restore:async(record)=>installLocal(record.snapshot,record.form,record.id),label:(record)=>"邮件整理 · "+record.snapshot.data.subject});}
  on("filter-account","change",()=>{selectedAccount=$("filter-account").value;renderFolders();return load();});on("search-form","submit",(e)=>{e.preventDefault();return load();});on("more-messages","click",()=>load(true));
  for(const[kind,id]of [["read","mark-read"],["unread","mark-unread"],["move","move-message"],["delete","delete-message"]])on(id,"click",()=>remoteAction(kind));
  for(const[kind,id]of [["reply","reply"],["reply_all","reply-all"],["forward","forward"]])on(id,"click",()=>compose(kind,detail));
  on("download-html","click",()=>{if(detail?.content.html)saveFile(new Blob([detail.content.html],{type:"text/plain"}),"original-message.html");});on("download-mime","click",()=>detail?.mail.data.mime&&download(detail.mail.data.mime.hash,"original-message.eml"));
  on("edit-local","click",()=>{if(detail&&io.available())installLocal(detail.mail);});on("local-form","submit",saveLocal);on("local-close","click",async()=>{io.drafts.autoSave("mail-local");await io.drafts.flush();localEditor=null;$("local-dialog").close();});$("local-form").addEventListener("input",()=>io.drafts.autoSave("mail-local"));$("local-form").addEventListener("change",()=>io.drafts.autoSave("mail-local"));$("local-dialog").addEventListener("cancel",(event)=>{event.preventDefault();$("local-close").click();});
  return{reset,controls,renderAccounts,load,select,open,content,download,mountDrafts,get accountId(){return selectedAccount;},get detail(){return detail;}};
}
