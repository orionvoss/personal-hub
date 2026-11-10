import {$,node} from "/assets/shared/dom.js";
import {createDraftManager} from "/assets/shared/drafts.js";
import {createMailSession,status} from "./session.js";
import {createAccounts} from "./accounts.js";
import {createMessages} from "./messages.js";
import {createCompose} from "./compose.js";
import {createOutbox} from "./outbox.js";
import {createMailConflicts} from "./conflicts.js";
import {mountDeepLink,createReferenceList} from "/assets/shared/references.js";
import {validateMail} from "./snapshot.js";
const pageUrl=new URL(window.location.href),authorization=pageUrl.searchParams.get("authorization");
let authorizationNotice=authorization==="complete"?{text:"邮箱授权已完成，可同步读取邮件。",error:false}:authorization==="failed"?{text:"邮箱授权未完成，请在账户设置中重新授权。",error:true}:null;
if(authorizationNotice){pageUrl.searchParams.delete("authorization");history.replaceState(history.state,"",pageUrl.pathname+pageUrl.search+pageUrl.hash);status(authorizationNotice.text,authorizationNotice.error);}
let accounts,messages,compose,outbox,conflicts,features=[];
const targetPanel=node("section"),targetLinks=node("ul");targetPanel.hidden=true;$("message-detail").before(targetPanel);
const io=createMailSession({controls:()=>features.forEach((f)=>f.controls()),reset:()=>features.forEach((f)=>f.reset()),
  async refreshed(){accounts.render();messages.renderAccounts();compose.render(messages.accountId);outbox.render(messages.accountId);await messages.load();if(!io.session?.offline)await accounts.loadConfig();},
  activated(){if(!authorizationNotice)return false;status(authorizationNotice.text,authorizationNotice.error);authorizationNotice=null;return true;},
  confirmed:(result,item)=>compose.confirmed(result,item),rejected:(error)=>status(error.message,true)});
outbox=createOutbox({io,accountLabel:(id)=>accounts.label(id)});
accounts=createAccounts({io,queue:outbox.queue,select:async(id)=>{await messages.select(id);compose.render(id);outbox.render(id);}});
messages=createMessages({io,accountLabel:accounts.label,queue:outbox.queue,compose:(mode,detail)=>compose.open(mode,detail)});
compose=createCompose({io,queue:outbox.queue,accountLabel:accounts.label,getAccount:()=>messages.accountId});
conflicts=createMailConflicts({io});features=[accounts,messages,compose,outbox,conflicts];
const targetReferences=createReferenceList({io,container:targetLinks});features.push({controls(){},reset(){targetReferences.reset();targetPanel.replaceChildren();targetPanel.hidden=true;}});
createDraftManager({io,area:"mail",show:status});messages.mountDrafts();compose.mountDrafts();
$("filter-account").addEventListener("change",()=>{compose.render($("filter-account").value);outbox.render($("filter-account").value);});
mountDeepLink(io,{allowed:["object"],show:(error)=>status(error.message,true),open:async(_kind,id)=>{
  const own=io.session,snapshot=own.offline?own.state.get("mail:"+id):(await io.api("/mail/objects/"+id)).mail;if(own!==io.session)return;
  if(!snapshot||snapshot.deleted||snapshot.id!==id)throw new Error("这项邮件对象已删除，或未在本机缓存。");validateMail(snapshot);
  if(snapshot.kind==="message"){await messages.open(snapshot);if(own===io.session)$("message-detail").scrollIntoView({block:"start"});return;}
  const d=snapshot.data,lines=[],title={account:"来源邮箱",folder:"邮件文件夹",draft:"Hub 邮件草稿",operation:"邮件操作记录"}[snapshot.kind];let links=[];
  if(snapshot.kind==="account")lines.push(d.label,d.address||"尚未绑定邮箱地址","来源："+(d.provider==="graph"?"Outlook":"cloud-mail"),"连接状态："+({ready:"已授权",authorization_required:"需要授权",expired:"授权已过期",error:"连接错误",disconnected:"已断开"}[d.status]||d.status),"启用："+(d.enabled?"是":"否"),"上次同步："+(d.last_sync_at||"尚未同步"));
  else if(snapshot.kind==="folder"){if(d.remote_missing)throw new Error("此原邮箱文件夹已不存在，引用仍保留。");lines.push(d.display_name,"来源邮箱："+accounts.label(d.account_id),"原邮箱文件夹 ID："+d.remote_id);}
  else if(snapshot.kind==="draft"){lines.push(d.subject||"（无主题）","来源邮箱："+accounts.label(d.account_id),"收件人："+d.to.map((v)=>v.address).join(", "),"抄送："+d.cc.map((v)=>v.address).join(", "),"密送："+d.bcc.map((v)=>v.address).join(", "),"\n"+d.body_text,"\n附件："+(d.attachments.map((v)=>v.name+" · "+v.bytes+" 字节").join("；")||"无"));links=d.links;}
  else if(snapshot.kind==="operation"){lines.push("来源邮箱："+accounts.label(d.account_id),"操作："+({sync:"同步原邮箱",send:"发送",save_draft:"保存原邮箱草稿",set_read:"更改已读状态",move:"移动",delete:"删除"}[d.action.type]||d.action.type),"结果："+({queued:"等待明确执行",in_flight:"执行中",accepted:"原邮箱已接受，尚未确认送达",confirmed:"已核对完成",unknown:"结果未知，不会自动再次执行",failed:"失败",cancelled:"已取消",conflict:"源数据已改变"}[d.state]||d.state));if(d.frozen_draft){lines.push("主题："+d.frozen_draft.subject,"收件人："+d.frozen_draft.to.map((v)=>v.address).join(", "),"\n"+d.frozen_draft.body_text);links=d.frozen_draft.links;}}
  if(d.error)lines.push("提示："+d.error);targetPanel.replaceChildren(node("h2",title),node("p","只读查看 · 版本 "+snapshot.version+" · "+snapshot.id,"meta"),node("pre",lines.join("\n")),node("h3","关联"),targetLinks);targetReferences.render(links);targetPanel.hidden=false;targetPanel.scrollIntoView({block:"start"});
}});
io.lock();
