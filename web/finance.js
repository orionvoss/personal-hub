"use strict";
(() => {
 const $=id=>document.getElementById(id), codes=["CNY","GBP","USD","EUR","JPY","HKD","SGD","AUD"];
 const labels={income:"收入",expense:"支出",transfer:"转账",adjustment:"余额调整"};
 let session=null,pending=null,busy=false,editing=null,armed=false,accounts=[],balances={},ref=null,categories=[],offset=0,stamp=null,history=null,summary=null;
 let accountMore=false,epoch=0,activeFilter=null;
 let billPlans=null,billPeriods=null,billPlanCursor="",billPlanStamp=null,billCursor=null,billStamp=null,billToday=null,billFilter=null,billDeleted=false;
 const billLabels={future:"未来计划",due:"今天到期",overdue:"逾期待处理",skipped:"已跳过",confirmed:"已确认",transaction_deleted:"已确认／交易已删除"};
 const errors={
  version_conflict:"版本冲突，输入已保留。请载入最新版本后重新编辑。",stale_finance_balance:"余额或开账设置已变化，输入已保留。请载入最新版本后确认目标余额。",
  finance_refresh_required:"读取期间数据已变化。请刷新第一页，重新取得完整明细与每日合计。",finance_deleted:"该记录已永久删除，不能恢复这个 ID。",
  finance_account_referenced:"账户币种仍有有效交易引用，无法删除。",finance_endpoint_identity:"币种端点身份不可改变；请为新的币种添加新配置。",
  before_finance_start:"交易日期不能早于账户币种起始日期。",future_finance_date:"实际交易日期不能晚于财务今天（Asia/Hong_Kong）。",
  balance_overflow:"当前余额或某个历史日末余额超出范围，未保存。",unequal_finance_transfer:"同币种转账两端金额必须精确相等。",
  invalid_finance_date_range:"结束日期不能早于开始日期。",invalid_finance_amount_range:"金额条件无效，范围包含两端，不能倒置。",
  finance_budget_exists:"该月份和币种已有预算，请刷新后编辑已有预算。",invalid_json:"字段或金额格式无效。金额最多八位有效小数，必须在规定范围内。",
  finance_endpoint_missing:"账户币种已移除或删除，请刷新后选择。",network:"连接失败，保存结果尚未确认。请重试冻结的原请求。",
  internal_error:"服务未确认保存结果，请重试冻结的原请求。",baseline_required:"请先重建完整恢复基线。",
  sync_protocol_upgrade_required:"请重新载入最新页面；服务要求同步协议 8。",unauthorized:"设备凭据已失效，请重新授权。",
  sync_generation_mismatch:"服务已恢复到新世代，请用新授权的设备重新连接。",idempotency_key_reused:"此请求键已用于其他内容，请重新打开表单。",
  use_finance_adjustment:"余额调整必须通过专用入口编辑。",money_overflow:"金额超出可表示范围。",finance_query_limit:"匹配超过十万笔，未返回部分结果；请缩小日期或筛选范围。",
  bill_rule_conflict:"计划已变化，输入已保留。请载入最新版本。",bill_account_conflict:"账户设置已变化，输入已保留。请载入最新版本重新核对。",
  bill_already_processed:"这一期已有处理事实，不能再次确认。请载入最新版本查看。",bill_period_immutable:"已处理账期不可改写，请通过关联交易编辑或删除实际账单。",
  bill_not_due:"未来期尚未到期，不能提前确认或跳过。",bill_currency_mismatch:"实际账户币种必须与当期计划币种一致。",
  bill_deleted:"计划已删除，未处理期已取消。",bill_ended:"计划已结束，不能恢复或修改规则。",bill_period_cancelled:"该月份不再有未处理计划。",
  invalid_bill_end:"结束日期不能早于该版规则的首次到期日。需要立即停止时请使用结束计划。",
  bill_query_limit:"查询超过1000个计划或十万次候选检查，请指定计划或缩小日期范围；未返回部分结果。",
  bill_plan_limit:"计划规则历史达到256 KiB上限，请结束此计划并创建新计划。",invalid_bill_revisions:"计划规则最多256段，请结束此计划并创建新计划。"
 };
 function failure(code,status=0){return Object.assign(new Error(errors[code]||code),{code,status});}
 function status(text,error=false){$("status").textContent=text;$("status").classList.toggle("error",error);}
 function show(e){if(e.code==="cancelled")return;status(e.message,true);if($("editor").open)$("form-error").textContent=e.message;}
 function node(tag,text){const n=document.createElement(tag);if(text!==undefined)n.textContent=text;return n;}
 function on(id,type,fn){$(id).addEventListener(type,e=>{try{Promise.resolve(fn(e)).catch(show);}catch(x){show(x);}});}
 function safe(n){if(!Number.isSafeInteger(n)||n<0)throw failure("unsafe_sequence");}
 function lock(){
  document.querySelectorAll("[data-write]").forEach(n=>n.disabled=!session||session.baseline||busy||!!pending);
  document.querySelectorAll("#edit-form input,#edit-form select,#edit-form textarea").forEach(n=>{n.disabled=busy||!!pending||n.dataset.immutable==="true";});
  for(const id of ["refresh","next","previous","more-accounts","reload","close","connect"])$(id).disabled=busy||!!pending||(!session&&id!=="connect");
  document.querySelectorAll("#filters input,#filters select,#filters button,#month-form input,#month-form button,#bill-filter input,#bill-filter select,#bill-filter button,#bill-plans-filter input,#bill-plans-filter button").forEach(n=>n.disabled=!session||busy||!!pending);
  $("retry-editor").hidden=!pending;$("retry-editor").disabled=busy||!session;
  $("pending").hidden=!pending;$("retry").disabled=busy||!session;$("baseline").hidden=!session?.baseline;
  $("baseline").disabled=busy||!!pending;$("delete").hidden=!editing?.snapshot||editing?.mode==="bill-period";
  $("save").hidden=editing?.mode==="bill-period"&&!['due','overdue'].includes(editing.period?.status)||editing?.mode==="bill"&&!!editing.snapshot?.data.ended_on;
  $("bill-plans-next").disabled=!session||busy||!!pending||!billPlans?.has_more;$("bill-periods-next").disabled=!session||busy||!!pending||!billPeriods?.has_more;
  $("previous").disabled=busy||!!pending||offset===0;$("next").disabled=busy||!!pending||!history?.has_more;
 }
 function disconnect(){
  epoch++;if(session)session.controller.abort();session=null;pending=null;busy=false;editing=null;accounts=[];balances={};summary=null;history=null;
  $("credential").value="";$("editor").close();
  for(const id of ["account-list","transactions","daily","month-list","category-totals","bill-plans","bill-periods"])$(id).replaceChildren();
  billPlans=null;billPeriods=null;billCursor=null;billFilter=null;$("bill-page-info").textContent="";
  $("page-info").textContent="";lock();status("已退出连接，内存凭据和未确认请求已清除。");
 }
 async function api(path,method="GET",body,discovery=false){
  const own=session;if(!own)throw failure("cancelled");
  const headers={Authorization:own.authorization};
  if(!discovery){headers["X-Personal-Hub-Generation"]=own.generation;headers["X-Personal-Hub-Sync-Protocol"]="8";}
  if(body!==undefined)headers["Content-Type"]="application/json";
  let response,data;
  try{response=await fetch(path,{method,headers,body:body===undefined?undefined:JSON.stringify(body),credentials:"omit",mode:"same-origin",redirect:"error",cache:"no-store",signal:own.controller.signal});data=await response.json();}
  catch(_){if(own!==session)throw failure("cancelled");throw failure("network");}
  if(own!==session)throw failure("cancelled");
  if(!response.ok){
   const e=failure(data.error,response.status);
   if(["unauthorized","sync_generation_mismatch","sync_protocol_upgrade_required"].includes(e.code)){disconnect();status(e.message,true);}
   if(e.code==="baseline_required"&&session)session.baseline=true;throw e;
  }return data;
 }
 async function connect(){
  const file=$("credential").files[0];if(!file)return;
  disconnect();const ticket=epoch;if(file.size>1024)throw new Error("凭据文件过大。");
  const text=await file.text();if(ticket!==epoch)return;
  const match=/^Authorization: (Bearer phub1\.[A-Za-z0-9_-]{1,64}\.[0-9a-f]{64})\r?\n?$/.exec(text);
  if(!match)throw new Error("请选择本机 device add 生成的凭据文件。");
  session={authorization:match[1],controller:new AbortController(),generation:null,baseline:true,state:new Map()};
  try{
   const me=await api("/devices/me","GET",undefined,true);if(me.sync_protocol!==8)throw failure("sync_protocol_upgrade_required");
   session.generation=me.sync_generation;session.baseline=me.baseline_required;safe(me.acknowledged_cursor);$("credential").value="";
   await refresh();if(session?.baseline)status("恢复后的新设备须先应用并确认完整基线。");
  }catch(e){disconnect();throw e;}
 }
 const validateFinance=validatePersonalHubFinance;
 async function baseline(){
  if(!session||pending||busy)return;busy=true;lock();const own=session;
  try{let cursor=0;own.state.clear();
   while(true){
    const page=await api("/sync/changes?after="+cursor+"&limit=200");
    for(const change of page.changes){
     if(!["record","todo","event","series","finance"].includes(change.entity_type))throw failure("sync_protocol_upgrade_required");
     const s=change[change.entity_type];safe(change.sequence);safe(s.version);if(change.entity_type==="finance")validateFinance(s);
     own.state.set(change.entity_type+":"+s.id,s);
    }
    safe(page.next_cursor);await api("/sync/ack","POST",{cursor:page.next_cursor});cursor=page.next_cursor;if(!page.has_more)break;
   }own.baseline=false;status("全部类型基线已应用并确认。");
  }finally{busy=false;lock();}
 }
 function option(select,value,text){const o=node("option",text);o.value=value;select.append(o);}
 function selectCodes(select,value){select.replaceChildren();for(const code of codes)option(select,code,code);select.value=value||"CNY";}
 selectCodes($("currency"));
 function rounded(s){let negative=s.startsWith("-");if(negative)s=s.slice(1);let[w,f=""]=s.split(".");let n=BigInt(w)*100000000n+BigInt(f.padEnd(8,"0"));let c=(n+500000n)/1000000n;return(negative&&c>0n?"-":"")+(c/100n).toString()+"."+(c%100n).toString().padStart(2,"0");}
 const endpoints=()=>accounts.flatMap(a=>a.data.currencies.map(c=>({...c,account:a})));
 const endpoint=id=>endpoints().find(e=>e.id===id);
 function endpointText(id){const e=endpoint(id);return e?e.account.data.name+" / "+e.currency:id;}
 async function loadAccounts(){
  accounts=[];balances={};let after="",sequence=null;
  do{
   const r=await api("/finance/accounts?limit=100&after="+encodeURIComponent(after));
   safe(r.reference_sequence);if(sequence!==null&&sequence!==r.reference_sequence)throw failure("finance_refresh_required");
   sequence=r.reference_sequence;ref=r.reference;accounts.push(...r.accounts);Object.assign(balances,r.balances);
   for(const a of r.accounts)safe(a.version);
   after=r.next_after;accountMore=r.has_more;if(accounts.length>10000)throw new Error("账户超过页面一万项上限。");
  }while(accountMore);
  $("more-accounts").hidden=true;renderAccounts();
 }
 function button(text,action){const b=node("button",text);b.type="button";b.dataset.write="";b.addEventListener("click",()=>Promise.resolve(action()).catch(show));return b;}
 function renderAccounts(){
  $("account-list").replaceChildren();const filter=$("account-filter"),old=filter.value;filter.replaceChildren();option(filter,"","全部账户");
  for(const a of accounts){
   option(filter,a.id,a.data.name);const card=node("div");card.className="card";card.append(node("strong",a.data.name),button("编辑账户",()=>openAccount(a.id)));
   for(const c of a.data.currencies){
    const p=node("p",c.currency+" "+(balances[c.id]?.display??"余额未知")+" · 起始 "+c.start_date);
    p.append(button("余额调整",()=>openAdjust(null,c.id)));card.append(p);
   }$("account-list").append(card);
  }if([...filter.options].some(o=>o.value===old))filter.value=old;
 }
 function buildFilterQuery(){
  const q=new URLSearchParams({limit:"25",offset:String(offset)});
  for(const[id,key]of [["start","start_date"],["end","end_date"],["note","note"],["account-filter","account"]])if($(id).value)q.set(key,$(id).value);
  if($("category").value!=="__all__")q.set("category",$("category").value.slice(2));
  const types=[...document.querySelectorAll('[name="types"]:checked')].map(n=>n.value);q.set("types",types.join(",")||"none");
  if($("minimum").value||$("maximum").value){
   q.set("currency",$("currency").value);
   if($("amount-mode").value==="exact"){if($("minimum").value)q.set("exact_amount",$("minimum").value);else throw new Error("请填写精确金额。");}
   else{if($("minimum").value)q.set("min_amount",$("minimum").value);if($("maximum").value)q.set("max_amount",$("maximum").value);}
  }
  if(stamp!==null)q.set("at_sequence",String(stamp));return q;
 }
 function filterQuery(){
  if(stamp===null)activeFilter=buildFilterQuery();
  const q=new URLSearchParams(activeFilter);q.set("offset",String(offset));
  if(stamp!==null)q.set("at_sequence",String(stamp));else q.delete("at_sequence");
  return q;
 }
 async function loadHistory(){
  const r=await api("/finance/transactions?"+filterQuery());safe(r.reference_sequence);stamp=r.reference_sequence;history=r;
  $("page-info").textContent="第 "+(offset/25+1)+" 页 · 共 "+r.total+" 笔 · 每日合计覆盖全部匹配记录；有并发变更须刷新 · 读取序号 "+stamp;
  $("transactions").replaceChildren();$("daily").textContent="财务今天 "+r.reference.today+" · "+r.reference.time_zone;
  let date=null;
  for(const s of r.transactions){
   safe(s.version);const t=s.data;
   if(date!==t.date){
    date=t.date;const d=r.daily.find(d=>d.date===date);let title=date;
    for(const c of d?.currencies||[]){title+=" · "+c.currency;if(c.income)title+=" 收入 "+c.income.display;if(c.expense)title+=" 支出 "+c.expense.display;}
    $("transactions").append(node("h3",title));
   }
   const card=node("div");card.className="card";
   let text=labels[t.kind]+" "+t.minute+" · "+t.category;
   for(const k of ["from","to"])if(t[k])text+=" · "+(k==="from"?"付 ":"收 ")+endpointText(t[k].endpoint)+" "+rounded(t[k].amount);
   card.append(node("strong",text),node("p",t.note),button("查看 / 编辑",()=>openTransaction(s.id)));
   $("transactions").append(card);
  }
  if(!r.total)$("transactions").append(node("p","没有符合当前筛选的账单。"));lock();
 }
 async function loadMonth(){
  const r=await api("/finance/month?month="+$("month-value").value);summary=r;$("month-list").replaceChildren();
  for(const c of r.currencies){
   const card=node("div");card.className="card";
   card.append(node("strong",c.currency+" · 收入 "+c.income.display+" · 支出 "+c.expense.display+" · 结余 "+c.net.display),
    node("p","预算 "+(c.budget?rounded(c.budget.data.limit):"未设置")+" · 已用 "+c.budget_used.display+(c.remaining?" · 剩余 "+c.remaining.display:"")),
    button(c.budget?"编辑预算":"设置预算",()=>openBudget(c)));$("month-list").append(card);
  }
  $("category-totals").replaceChildren(node("h3","本月分类汇总"));
  for(const c of r.categories)$("category-totals").append(node("p",c.currency+" "+labels[c.kind]+" / "+(c.category||"未分类")+" "+c.amount.display));
 }
 async function refresh(){
  if(!session||pending||busy)return;busy=true;lock();
  try{
   await loadAccounts();if(!$("month-value").value)$("month-value").value=ref.today.slice(0,7);
   const r=await api("/finance/categories");categories=r.categories;
   const previous=$("category").value;$("category").replaceChildren();option($("category"),"__all__","全部");for(const c of categories)option($("category"),"v:"+c,c||"未分类");$("category").value=[...$("category").options].some(o=>o.value===previous)?previous:"__all__";
   offset=0;stamp=null;await loadHistory();await loadMonth();await loadBillPlans(false);await loadBillPeriods(false);status("数据已更新 · 财务今天 "+ref.today+" · "+ref.time_zone);
  }finally{busy=false;lock();}
 }

 function field(parent,id,label,value="",type="text"){
  const l=node("label",label),input=node(type==="textarea"?"textarea":type==="select"?"select":"input");input.id=id;
  if(!["textarea","select"].includes(type))input.type=type;input.value=value;l.append(input);parent.append(l);return input;
 }
 function moneyField(parent,id,label,value=""){const input=field(parent,id,label,value);input.inputMode="decimal";input.required=true;return input;}
 function begin(mode,snapshot,title){
  if(!session||session.baseline||busy||pending)return false;
  editing={mode,snapshot};armed=false;$("delete").textContent="删除";$("fields").replaceChildren();$("form-error").textContent="";$("editor-title").textContent=title;
  $("save").textContent="保存";
  if(!$("editor").open)$("editor").showModal();$("editor-title").focus();lock();return true;
 }
 function currencyRow(c){
  const row=node("div");row.className="currency-row";row.dataset.endpoint=c?.id||crypto.randomUUID();
  const s=field(row,"code-"+row.dataset.endpoint,"币种","","select");selectCodes(s,c?.currency);
  if(c){s.dataset.immutable="true";s.disabled=true;}
  moneyField(row,"initial-"+row.dataset.endpoint,"起始金额（可负；最多八位有效小数）",c?.initial||"0");
  const start=field(row,"start-"+row.dataset.endpoint,"起始日期",c?.start_date||ref.today,"date");start.required=true;
  const remove=node("button","移除此币种配置");remove.type="button";remove.addEventListener("click",()=>{if(!busy&&!pending)row.remove();});row.append(remove);$("currencies").append(row);
 }
 async function openAccount(id){
  let snapshot=null;if(id){snapshot=(await api("/finance/entries/"+id)).finance;}
  if(!begin("account",snapshot,id?"编辑账户":"新建账户"))return;
  field($("fields"),"account-name","账户名称",snapshot?.data.name||"").required=true;
  $("fields").append(node("p","初始金额是起始日期当天所有交易之前的余额；此前余额未知。已有币种身份固定，改币种请添加新配置。"));
  const rows=node("div");rows.id="currencies";$("fields").append(rows);
  for(const c of snapshot?.data.currencies||[null])currencyRow(c);
  const add=node("button","添加币种");add.type="button";add.addEventListener("click",()=>{if(!busy&&!pending&&rows.children.length<8)currencyRow(null);});$("fields").append(add);lock();
 }
 function endpointField(parent,id,label,value){
  const s=field(parent,id,label,"","select");option(s,"","请选择账户币种");
  for(const e of endpoints())option(s,e.id,e.account.data.name+" / "+e.currency);s.value=value||"";return s;
 }
 function transactionFields(t){
  const f=$("fields"),kind=field(f,"kind","类型","","select");
  for(const[k,l]of Object.entries(labels))if(k!=="adjustment")option(kind,k,l);kind.value=t?.kind||"expense";
  const date=field(f,"date","业务日期",t?.date||ref.today,"date");date.max=ref.today;date.required=true;
  field(f,"minute","分钟时间（与业务日期分开）",t?.minute||"12:00","time").required=true;
  const legs=node("div");legs.className="grid";f.append(legs);
  for(const[k,l]of [["from","付款"],["to","收款"]]){
   const box=node("div");box.id=k+"-box";legs.append(box);
   endpointField(box,k+"-endpoint",l+"账户币种",t?.[k]?.endpoint);
   moneyField(box,k+"-amount",l+"实际金额",t?.[k]?.amount||"");
  }
  field(f,"category-value","分类（建议或自定义）",t?.category||"其他").setAttribute("list","suggestions");
  const suggestions=node("datalist");suggestions.id="suggestions";for(const x of new Set([...categories,"餐饮","交通","购物","居住","工资","其他"]))option(suggestions,x,x);f.append(suggestions);
  field(f,"note-value","备注",t?.note||"","textarea");
  const budget=field(f,"budget-flag","计入预算（只适用于普通支出）","","checkbox");budget.checked=t?.included_in_budget??true;
  function roles(){
   $("from-box").hidden=kind.value==="income";$("to-box").hidden=kind.value==="expense";
   $("from-amount").required=kind.value!=="income";$("to-amount").required=kind.value!=="expense";
   $("from-endpoint").required=kind.value!=="income";$("to-endpoint").required=kind.value!=="expense";
  }kind.addEventListener("change",roles);roles();
 }
 async function openTransaction(id){
  const snapshot=id?(await api("/finance/entries/"+id)).finance:null;
  if(snapshot?.data.kind==="adjustment"){const t=snapshot.data;return openAdjust(snapshot,(t.from||t.to).endpoint);}
  if(!begin("transaction",snapshot,id?"编辑账单（整笔）":"记一笔"))return;
  transactionFields(snapshot?.data);lock();
 }
 async function openAdjust(snapshot,id){
  const e=endpoint(id);if(!e)throw new Error("请刷新账户清单。");
  const current=await api("/finance/entries/"+e.account.id);const b=current.balances[id];
  if(!b)throw new Error("起始日期之前余额未知，不能调整。");
  if(!begin("adjust",snapshot,"专用余额调整 · "+endpointText(id)))return;
  editing.endpoint=id;editing.accountVersion=current.finance.version;editing.expected=b.exact;
  const selector=endpointField($("fields"),"adjust-endpoint","调整账户币种（更换后重新核对目标余额）",id);
  selector.addEventListener("change",()=>{if(selector.value)openAdjust(snapshot,selector.value).catch(show);});
  $("fields").append(node("p","当前精确余额 "+b.exact+"；保存漏记补记差额，不进入收支或预算。账户设置和余额会在同一事务再次核对。"));
  moneyField($("fields"),"target","目标余额（可负）",b.exact);
  const date=field($("fields"),"date","业务日期",snapshot?.data.date||ref.today,"date");date.max=ref.today;date.required=true;
  field($("fields"),"minute","分钟时间",snapshot?.data.minute||"12:00","time").required=true;
  field($("fields"),"note-value","备注",snapshot?.data.note||"","textarea");lock();
 }
 function openBudget(c){
  if(!begin("budget",c.budget,"月预算 · "+summary.month+" / "+c.currency))return;
  editing.month=summary.month;editing.currency=c.currency;
  moneyField($("fields"),"budget-limit","正数上限",c.budget?.data.limit||"");lock();
 }
 async function loadBillPlans(next=false){
  if(!next){billPlanCursor="";billPlanStamp=null;billDeleted=$("bill-deleted").checked;}
  else billPlanCursor=billPlans.next_after;
  const q=new URLSearchParams({limit:"25",include_deleted:String(billDeleted),after:billPlanCursor});if(next)q.set("at_sequence",billPlanStamp);
  try{const r=await api("/finance/bills?"+q);billPlans=r;billPlanStamp=r.reference_sequence;$("bill-plans").replaceChildren();
   for(const s of r.plans){const card=node("div");card.className="card";const latest=s.data?.revisions.at(-1);
    card.append(node("strong",s.deleted?"已删除计划":latest.terms.name),node("small","计划 ID "+s.id));
    if(!s.deleted){card.append(node("p",(s.data.ended_on?"已结束 · "+s.data.ended_on:"每月 "+latest.terms.day+" 日")+" · 默认自 "+latest.from_month+" 起 · 计划 "+latest.terms.amount+" "+latest.terms.currency+" · "+labels[latest.terms.kind]),button("查看 / 编辑计划",()=>openBill(s.id)));}
    card.append(button("查看已处理期",async()=>{$("bill-plan-id").value=s.id;$("bill-status").value="processed";await loadBillPeriods(false);lock();}));$("bill-plans").append(card);
   }$("bill-plans").append(node("p","本页 "+r.plans.length+" 个计划"+(r.has_more?"，还有下一页。":"，已到末页。")));
  }catch(e){billPlans=null;$("bill-plans").replaceChildren(node("p","计划查询失败，请读取第一页。"));throw e;}
 }
 async function loadBillPeriods(next=false){
  if(!next){billCursor=null;billStamp=null;billToday=null;billFilter={status:$("bill-status").value};
   for(const[key,id]of [["plan_id","bill-plan-id"],["start_date","bill-start"],["end_date","bill-end"]])if($(id).value)billFilter[key]=$(id).value;
  }else billCursor=billPeriods.next;
  const q=new URLSearchParams({...billFilter,limit:"25"});if(next){q.set("after_date",billCursor.after_date);q.set("after_id",billCursor.after_id);q.set("at_sequence",billStamp);q.set("at_today",billToday);}
  try{const r=await api("/finance/bill-periods?"+q);billPeriods=r;billStamp=r.reference_sequence;billToday=r.reference.today;$("bill-periods").replaceChildren();
   for(const p of r.periods){const card=node("div");card.className="card";card.append(node("strong",p.terms.name+" · "+p.month+" · "+billLabels[p.status]),node("p","到期 "+p.due_date+" · 计划 "+p.terms.amount+" "+p.terms.currency));
    if(p.transaction&&!p.transaction.deleted){card.append(node("p","当前实际 "+labels[p.transaction.data.kind]+" · "+p.transaction.data.date));for(const [side,leg] of [["付款",p.transaction.data.from],["收款",p.transaction.data.to]])if(leg)card.append(node("p",side+" "+leg.amount+" · "+endpointText(leg.endpoint)));}
    card.append(button("单期详情 / 手动确认",()=>openBillPeriod(p.plan_id,p.month)));$("bill-periods").append(card);
   }$("bill-page-info").textContent="本页 "+r.periods.length+" 期"+(r.has_more?"，还有下一页；这不是全部结果。":"，已到末页。")+" · 财务今天 "+r.reference.today+" · 范围 "+r.bounds.start_date+" 至 "+r.bounds.end_date;
  }catch(e){billPeriods=null;$("bill-periods").replaceChildren();$("bill-page-info").textContent="账期查询失败，请读取第一页；未显示旧结果。";throw e;}
 }
 async function billPage(action){if(!session||busy||pending)return;busy=true;lock();try{await action();}finally{busy=false;lock();}}
 async function openBill(id){
  const s=id?(await api("/finance/entries/"+id)).finance:null;
  if(!begin("bill",s,id?"周期计划详情与编辑":"新建周期计划"))return;
  const f=$("fields"),p=s?.data,r=p?.revisions.at(-1),t=r?.terms;
  f.append(node("p",p?.ended_on?"已结束。旧待处理仍可处理，规则不能恢复；删除会取消全部未处理期。":"首期月份固定。修改规则与默认值从下一个自然月生效；本月和过去保留原计划信息。结束保留今天及以前待处理；删除取消全部未处理期，真实交易保留。"));
  field(f,"bill-name","计划名称",t?.name||"").required=true;
  const first=field(f,"bill-first","首期月份",p?.start_month||ref.today.slice(0,7),"month");first.required=true;if(s)first.dataset.immutable="true";
  const day=field(f,"bill-day","每月原始锚点日（1–31）",t?.day||31,"number");day.min="1";day.max="31";day.step="1";day.required=true;
  const kind=field(f,"bill-kind","实际交易类型","","select");option(kind,"expense","普通支出");option(kind,"income","普通收入");kind.value=t?.kind||"expense";
  endpointField(f,"bill-endpoint","默认账户币种",t?.endpoint).required=true;
  moneyField(f,"bill-amount","计划金额（最多八位有效小数）",t?.amount||"");
  field(f,"bill-until","可选结束日期（包含当天）",r?.end_date||"","date");
  field(f,"bill-category","默认分类",t?.category||"其他");field(f,"bill-note","默认备注",t?.note||"","textarea");
  const budget=field(f,"bill-budget","普通支出计入预算","","checkbox");budget.checked=t?.included_in_budget??true;
  if(p){f.append(node("h3","保留的规则版本"));for(const rev of p.revisions)f.append(node("p",rev.from_month+" 起 · 每月 "+rev.terms.day+" 日 · "+rev.terms.amount+" "+rev.terms.currency+(rev.end_date?" · 至 "+rev.end_date:"")));
   if(!p.ended_on){const end=button("结束计划",async()=>{if(!editing.endArmed){editing.endArmed=true;end.textContent="确认结束（保留今天及以前待处理）";return;}await submit({type:"end_bill"});});f.append(end);}
  }lock();
 }
 async function openBillPeriod(id,month){
  await loadAccounts();const r=await api("/finance/bills/"+id+"/periods/"+month),p=r.period;
  if(!begin("bill-period",p.finance,p.terms.name+" · "+month+" · "+billLabels[p.status]))return;
  editing.period=p;ref=r.reference;const f=$("fields");
  f.append(node("p","原到期日 "+p.due_date+" · 计划金额 "+p.terms.amount+" "+p.terms.currency+" · "+endpointText(p.terms.endpoint)));
  if(['due','overdue'].includes(p.status)){
   f.append(node("p","以下为真实入账表单。确认将同时保存交易和账期，重复点击或网络重试不会生成第二笔。"));
   if(!p.default_endpoint_valid)f.append(node("p","原默认账户币种已失效或尚未开账。请明确选择同币种的有效账户；系统不会自动替换。"));
   const leg={endpoint:p.terms.endpoint,amount:p.terms.amount};transactionFields({kind:p.terms.kind,date:r.reference.today,minute:"12:00",from:p.terms.kind==="expense"?leg:null,to:p.terms.kind==="income"?leg:null,category:p.terms.category,note:p.terms.note,included_in_budget:p.terms.included_in_budget});
   $("kind").dataset.immutable="true";
   for(const id of ['from-endpoint','to-endpoint']){const select=$(id),value=select.value;for(const o of [...select.options])if(o.value&&endpoint(o.value)?.currency!==p.terms.currency)o.remove();select.value=value;}
   $("save").textContent="手动确认并入账";
   const skip=button("跳过这一期",async()=>{if(!editing.skipArmed){editing.skipArmed=true;skip.textContent="确认跳过（不能撤销）";return;}await submit({type:"skip_bill",plan_id:p.plan_id,plan_version:p.plan_version,month:p.month});});f.append(skip);
  }else if(p.status==="future"){f.append(node("p","未来计划可查看，到期后才能手动确认或跳过。"));}
  else {f.append(node("p","已处理事实永久保留，这一期不会重新开放。"));
   const h=p.finance.data.handling;if(h.status==="confirmed"){const a=h.actual,leg=a.from||a.to;f.append(node("p","首次确认实际金额 "+leg.amount+" "+p.terms.currency+" · 日期 "+a.date+" "+a.minute+" · 交易 ID "+h.transaction_id));
    if(p.transaction.deleted)f.append(node("p","关联交易已永久删除，不再贡献余额、收支或预算；原账期仍保持已确认。"));else {f.append(node("p","当前真实交易 · "+labels[p.transaction.data.kind]+" · "+p.transaction.data.date+" "+p.transaction.data.minute));for(const [side,leg] of [["付款",p.transaction.data.from],["收款",p.transaction.data.to]])if(leg)f.append(node("p",side+" "+leg.amount+" · "+endpointText(leg.endpoint)));f.append(button("查看 / 编辑关联真实交易",()=>openTransaction(h.transaction_id)));}}
  }lock();
 }
 function operation(){
  const f=$("fields");
  if(editing.mode==="bill"){
   const e=endpoint($("bill-endpoint").value);if(!e)throw new Error("请选择有效的账户币种。");
   const terms={name:$("bill-name").value,day:Number($("bill-day").value),kind:$("bill-kind").value,currency:e.currency,endpoint:e.id,amount:$("bill-amount").value,category:$("bill-category").value,note:$("bill-note").value,included_in_budget:$("bill-budget").checked};
   const op={type:editing.snapshot?"edit_bill":"create_bill",terms,end_date:$("bill-until").value||null};if(!editing.snapshot)op.start_month=$("bill-first").value;return op;
  }
  if(editing.mode==="account"){
   const currencies=[...f.querySelectorAll(".currency-row")].map(row=>{
    const id=row.dataset.endpoint;return{id,currency:$("code-"+id).value,initial:$("initial-"+id).value,start_date:$("start-"+id).value};
   });
   return{type:"put",data:{type:"account",name:$("account-name").value,currencies}};
  }
  if(editing.mode==="budget")return{type:"put",data:{type:"budget",month:editing.month,currency:editing.currency,limit:$("budget-limit").value}};
  if(editing.mode==="adjust")return{type:"adjust",endpoint:editing.endpoint,account_version:editing.accountVersion,expected_balance:editing.expected,target_balance:$("target").value,date:$("date").value,minute:$("minute").value,note:$("note-value").value};
  const kind=$("kind").value;
  const data={type:"transaction",kind,date:$("date").value,minute:$("minute").value,
   from:kind==="income"?null:{endpoint:$("from-endpoint").value,amount:$("from-amount").value},
   to:kind==="expense"?null:{endpoint:$("to-endpoint").value,amount:$("to-amount").value},
   category:$("category-value").value,note:$("note-value").value,included_in_budget:$("budget-flag").checked};
  if(editing.mode==="bill-period"){
   if(!['due','overdue'].includes(editing.period.status))throw new Error("该账期不能再次或提前确认。");
   const e=endpoint((data.from||data.to).endpoint);if(!e)throw new Error("请明确选择同币种的有效账户。");
   const {type,...transaction}=data;return{type:"confirm_bill",plan_id:editing.period.plan_id,plan_version:editing.period.plan_version,month:editing.period.month,account_version:e.account.version,transaction};
  }return{type:"put",data};
 }
 async function submit(op){
  if(!editing||pending||busy||session?.baseline)return;
  const request={request_id:crypto.randomUUID(),id:editing.mode==="bill-period"?editing.period.id:editing.snapshot?.id||crypto.randomUUID(),base_version:editing.mode==="bill-period"?editing.period.version:editing.snapshot?.version||0,operation:op};
  pending=JSON.parse(JSON.stringify(request));lock();await sendPending();
 }
 async function sendPending(){
  if(!pending||busy||!session)return;busy=true;lock();const frozen=pending,own=session;
  try{
   await api("/finance/commands","POST",frozen);pending=null;$("editor").close();editing=null;
   busy=false;await refresh();status("保存已确认。");
  }catch(e){
   if(own!==session)return;
   if(e.status>0&&e.status<500)pending=null;
   show(e);
  }finally{if(own===session){busy=false;lock();}}
 }
 async function reload(){
  if(!editing||busy||pending)return;const s=editing.snapshot;
  if(editing.mode==="account")return openAccount(s?.id);
  if(editing.mode==="transaction")return openTransaction(s?.id);
  if(editing.mode==="bill"){await loadAccounts();return openBill(s?.id);}
  if(editing.mode==="bill-period")return openBillPeriod(editing.period.plan_id,editing.period.month);
  if(editing.mode==="adjust")return openAdjust(s?(await api("/finance/entries/"+s.id)).finance:null,editing.endpoint);
  if(editing.mode==="budget"){const code=editing.currency;await loadMonth();return openBudget(summary.currencies.find(c=>c.currency===code));}
 }
 async function page(delta){
  if(busy||pending)return;const prior=offset;busy=true;lock();offset+=delta;
  try{await loadHistory();}catch(e){offset=prior;history=null;$("transactions").replaceChildren();$("daily").textContent="";$("page-info").textContent="查询失败，未显示旧明细或不完整合计。请修正条件或刷新第一页。";throw e;}finally{busy=false;lock();}
 }
 on("connect","click",connect);on("logout","click",disconnect);on("baseline","click",baseline);on("refresh","click",refresh);
 on("new-account","click",()=>openAccount());on("new-transaction","click",()=>openTransaction());on("more-accounts","click",refresh);
 on("filters","submit",async e=>{e.preventDefault();if(busy||pending)return;offset=0;stamp=null;await page(0);});
 on("next","click",()=>page(25));on("previous","click",()=>page(-25));
 on("month-form","submit",async e=>{e.preventDefault();if(busy||pending)return;busy=true;lock();try{await loadMonth();}finally{busy=false;lock();}});
 on("edit-form","submit",async e=>{e.preventDefault();if(!$("save").hidden&&$("edit-form").reportValidity())await submit(operation());});
 on("delete","click",async()=>{if(!armed){armed=true;$("delete").textContent="确认永久删除整项";return;}await submit({type:"delete"});});
 on("reload","click",reload);on("close","click",()=>{if(!busy&&!pending){$("editor").close();editing=null;}});
 on("retry-editor","click",sendPending);on("retry","click",sendPending);$("editor").addEventListener("cancel",e=>{if(pending||busy)e.preventDefault();});
 on("new-bill","click",()=>openBill());
 on("bill-plans-filter","submit",e=>{e.preventDefault();return billPage(()=>loadBillPlans(false));});
 on("bill-filter","submit",e=>{e.preventDefault();return billPage(()=>loadBillPeriods(false));});
 on("bill-plans-next","click",()=>billPage(()=>loadBillPlans(true)));on("bill-periods-next","click",()=>billPage(()=>loadBillPeriods(true)));
 lock();
})();
