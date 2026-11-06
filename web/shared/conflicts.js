// All concurrent edits require an explicit owner decision; no automatic merge.
const labels = { title:"标题", description:"描述", location:"地点", time:"时间区间", start_at:"开始", end_at:"结束", time_zone:"时区", start_date:"开始日期", end_date:"结束日期", content:"内容", completed:"已完成", deadline:"截止", plan:"计划", name:"名称", currencies:"币种设置", initial:"开账金额", currency:"币种", kind:"类型", date:"日期", minute:"时间", from:"付款端", to:"收款端", endpoint:"账户端点", amount:"金额", category:"分类", note:"备注", included_in_budget:"计入预算", month:"月份", limit:"预算", terms:"计划内容", operation:"操作", type:"方式", position:"重复位置", cancelled:"已取消", rule:"重复规则", exceptions:"单次例外", event:"默认事件", data:"内容", deleted:"已永久删除" };
function describe(value, level = 0) {
  if (value === null || value === undefined) return "无";
  if (typeof value === "boolean") return value ? "是" : "否";
  if (typeof value !== "object") return String(value);
  return Object.entries(value).filter(([key]) => !["id","version","created_at","updated_at","candidate_kind"].includes(key)).map(([key,val]) => "  ".repeat(level) + (labels[key] || key) + "：" + (val && typeof val === "object" ? "\n" + describe(val,level+1) : describe(val))).join("\n");
}
function node(tag, text) { const n=document.createElement(tag); if(text!==undefined)n.textContent=text; return n; }
function manualCommand(c) {
  if(c.current?.deleted||c.local?.deleted||c.local?.candidate_kind||!c.current||!c.local)return null;
  const kind=c.entity_type, choices=[], section=node("div"), setters=[];
  let local,remote,result,operation;
  if(kind==="todo") {local=c.local;remote=c.current;result=structuredClone(remote);operation=()=>({type:"set_planned_details",title:result.title,completed:result.completed,deadline:result.deadline??null,plan:result.plan??null});}
  else if(kind==="event") {local=c.local.data;remote=c.current.data;result=structuredClone(remote);operation=()=>({type:"replace",data:result});}
  else if(kind==="finance"&&["account","transaction"].includes(c.current.kind)) {local=c.local.data;remote=c.current.data;result=structuredClone(remote);operation=()=>({type:"put",data:result});}
  else return null;
  const groups=kind==="todo"?[ ["标题",["title"]],["完成状态",["completed"]],["截止信息",["deadline"]],["完整计划区间",["plan"]] ]:
    kind==="event"?[ ["标题",["title"]],["描述",["description"]],["地点",["location"]],["完整时间区间与时区",["time"]] ]:
    c.current.kind==="account"?[ ["账户名称",["name"]],["币种、开账与起始日期",["currencies"]] ]:
    [ ["备注",["note"]],["分类",["category"]],["计入预算",["included_in_budget"]],["交易类型、日期、双端与金额",["kind","date","minute","from","to"]] ];
  section.append(node("h4","逐项手动决定"),node("p","每个不同部分都需要你明确选择。本页不会替你组合并发修改。"));
  for(const [title,keys] of groups){
    const left=Object.fromEntries(keys.map(k=>[k,local[k]])),right=Object.fromEntries(keys.map(k=>[k,remote[k]]));
    if(JSON.stringify(left)===JSON.stringify(right))continue;
    const label=node("label",title+" "),select=node("select");select.setAttribute("aria-label",title+"采用哪一端");
    for(const [value,text] of [["","请选择"],["local","本地候选"],["remote","现在服务端值"]]){const option=node("option",text);option.value=value;select.append(option);}
    label.append(select);section.append(label);choices.push(select);
    setters.push(()=>{const source=select.value==="local"?local:remote;for(const key of keys){if(source[key]===undefined)delete result[key];else result[key]=structuredClone(source[key]);}});
  }
  if(!choices.length)return null;
  return {section,command(){if(choices.some(s=>!s.value))throw new Error("请为每个不同部分作出选择。");setters.forEach(set=>set());const command=structuredClone(c.command);command.operation=operation();return command;}};
}
export function mountConflicts(io) {
  const panel=node("section"); panel.setAttribute("aria-label","并发修改待确认");
  panel.className="conflict-panel";
  const heading=node("h2","并发修改待确认"), message=node("p"), list=node("div"), detail=node("div"), load=node("button","查看待处理冲突");
  panel.append(heading,node("p","同一对象的并发修改均保留候选。请比较后明确决定；永久删除的原 ID 不会恢复。"),load,message,list,detail);
  document.querySelector("main").append(panel);
  let busy=false;
  function available(){if(!io.session||io.pending||io.busy||busy)throw new Error("请先登录并处理未确认操作。");}
  async function run(action){try{available();busy=true;load.disabled=true;await action();}catch(e){message.textContent=e.message||String(e);}finally{busy=false;load.disabled=false;}}
  async function open(id){
    const {conflict:c}=await io.api("/sync/conflicts/"+id);
    detail.replaceChildren(node("h3",c.entity_type+" · "+c.entity_id));
    if(!c.base_available) detail.append(node("p","共同基准不可用。请恢复完整基线后重新编辑；本地候选仍保留。"));
    if(c.generation!==io.session.generation) detail.append(node("p","这是另一数据世代的候选，仅供核对，不能提交旧操作。"));
    const table=node("table"), head=node("tr"), thead=node("thead"), tbody=node("tbody");table.className="conflict-table";
    const titles=["共同旧值","本地候选","冲突时服务端值","现在服务端值"];
    for(const title of titles)head.append(node("th",title));
    const row=node("tr");[c.base,c.local,c.remote,c.current].forEach((value,index)=>{const cell=node("td"),pre=node("pre",describe(value));cell.dataset.label=titles[index];cell.append(pre);row.append(cell);});thead.append(head);tbody.append(row);table.append(thead,tbody);detail.append(table);
    const version=c.current?.version||0;
    detail.append(node("p","此次查看的服务端版本："+version+"。提交前会再次校验，其他端的新修改会阻止本次提交。"));
    detail.append(node("p","提交本地候选会执行其保存的正式操作。待办按候选完整内容提交；系列、计划、调整与账期仍遵守原操作的保留和关联规则。需要保留双方部分内容时，请逐项明确选择或通过正式编辑另作决定。"));
    async function decide(action,chosenCommand){
      const decision_id=crypto.randomUUID();
      const decision={decision_id,expected_version:version,action,confirm:true};
      if(action!=="keep_remote"){
        decision.command=structuredClone(chosenCommand||c.command);decision.command.request_id=decision_id;
        if(!chosenCommand&&action==="submit"&&!c.local?.deleted&&!c.local?.candidate_kind){
          if(c.entity_type==="todo")decision.command.operation={type:"set_planned_details",title:c.local.title,completed:c.local.completed,deadline:c.local.deadline??null,plan:c.local.plan??null};
          else if(["event","series"].includes(c.entity_type)&&decision.command.operation.type==="create")decision.command.operation.type="replace";
        }
        decision.command.base_version=action==="recreate"?0:version;
        if(action==="recreate"){
          const key={record:"record_id",todo:"todo_id",event:"event_id",series:"series_id",finance:"id"}[c.entity_type];
          decision.command[key]=crypto.randomUUID();
          if(c.entity_type==="event")decision.command.operation.type="create";
          if(c.entity_type==="series")decision.command.operation.type="create";
          if(c.entity_type==="todo"){
            const local=c.local;decision.command.operation=local.plan?{type:"create_with_plan",title:local.title,deadline:local.deadline||null,plan:local.plan}:local.deadline?{type:"create_with_deadline",title:local.title,deadline:local.deadline}:{type:"create",title:local.title};
          }
        }
      }
      const saved=await io.commit("/sync/conflicts/"+id+"/decision","POST",decision,()=>"处理决定已保存。");
      if(!saved?.saved){message.textContent="处理决定的结果尚未确认。请按原请求重试，或重新查看已保存的决定。";return;}
      message.textContent="处理决定已保存。正在提交；刷新后也可继续核对这个决定。";
      const applied=await io.commit("/sync/conflicts/"+id+"/apply","POST",{decision_id},async()=>{await io.refresh();return "处理结果已确认。";});
      await open(id);
      message.textContent=applied?"处理结果已确认。":"处理结果尚未确认，请核对已保存的决定和原请求状态。";
    }
    for(const [title,action] of [["保留服务端内容","keep_remote"],[c.current?.deleted?"将本地候选另建为新记录":"提交本地候选","submit"]]){
      const selected=c.current?.deleted&&action==="submit"?"recreate":action;
      const unsupported=selected==="recreate"&&(c.local?.deleted||c.local?.candidate_kind||(c.entity_type==="todo"&&c.local?.completed)||(c.entity_type==="series"&&c.local?.data?.exceptions?.length)||(c.entity_type==="finance"&&c.local?.kind==="account"));
      const button=node("button",title);button.disabled=c.generation!==io.session.generation||c.resolved||(!c.base_available&&selected!=="keep_remote")||!!unsupported;
      button.addEventListener("click",()=>run(()=>decide(selected)));detail.append(button);
      if(unsupported)detail.append(node("p","本地候选完整保留；完成状态、系列例外或账户身份等不能直接另建。请按正常业务入口明确新建并逐项核对，再决定是否关闭此候选。"));
    }
    const manual=manualCommand(c);
    if(manual){const button=node("button","提交逐项选择的结果");button.disabled=c.resolved||!c.base_available||c.generation!==io.session.generation;button.onclick=()=>run(()=>decide("submit",manual.command()));manual.section.append(button);detail.append(manual.section);}
    for(const d of c.decisions){
      const text=d.status===null?"尚未确认，可按原决定继续":d.status===200?"已确认":"提交时再次冲突，请重新查看并另作决定";
      detail.append(node("p","已保存的决定："+text));
      if(d.status===null&&d.client_id===io.session.clientId){const button=node("button","继续提交此前决定");button.onclick=()=>run(async()=>{await io.commit("/sync/conflicts/"+id+"/apply","POST",{decision_id:d.id},()=>io.refresh());await open(id);});detail.append(button);}
    }
  }
  let after="";
  async function page(){
    const result=await io.api("/sync/conflicts"+(after?"?after="+encodeURIComponent(after):""));
    for(const c of result.conflicts){const button=node("button",c.entity_type+" · "+c.entity_id+"：查看双方候选");button.onclick=()=>run(()=>open(c.id));list.append(button);}
    after=result.next_after||"";
    message.textContent=result.conflicts.length?"所有并发修改均需手动处理。":"没有待处理冲突。";
    if(result.has_more){const more=node("button","下一页冲突");more.onclick=()=>run(async()=>{more.remove();await page();});list.append(more);}
  }
  load.onclick=()=>run(async()=>{after="";list.replaceChildren();detail.replaceChildren();await page();});
}
