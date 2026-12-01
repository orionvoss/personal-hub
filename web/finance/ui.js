import { $, bindErrors } from "/assets/shared/dom.js";
const errors = {
  offline_cache_miss: "当前范围未缓存，请联网读取后再离线查看。",
  offline_unavailable: "此操作需要联网；离线输入可以保存为草稿。",
  offline_save_draft: "离线修改请保存草稿，联网核对后再明确提交。",
  offline_pending_requires_connection: "结果尚未确认的原请求须联网后原样重试，不会转为草稿。",
  version_conflict: "双方候选已保留，请到“并发修改待确认”比较后手动决定。",
  stale_finance_balance: "余额或开账设置已变化，输入已保留。请载入最新版本后确认目标余额。",
  finance_refresh_required: "读取期间数据已变化。请刷新第一页，重新取得完整明细与每日合计。",
  finance_deleted: "该记录已永久删除，不能恢复这个 ID。",
  finance_account_referenced: "账户币种仍有有效交易引用，无法删除。",
  finance_endpoint_identity: "币种端点身份不可改变；请为新的币种添加新配置。",
  before_finance_start: "交易日期不能早于账户币种起始日期。",
  future_finance_date: "实际交易日期不能晚于记账参考日期（Asia/Hong_Kong）。",
  balance_overflow: "当前余额或某个历史日末余额超出范围，未保存。",
  unequal_finance_transfer: "同币种转账两端金额必须精确相等。",
  invalid_finance_date_range: "结束日期不能早于开始日期。",
  invalid_finance_amount_range: "金额条件无效，范围包含两端，不能倒置。",
  finance_budget_exists: "该月份和币种已有预算，请刷新后编辑已有预算。",
  invalid_json: "字段或金额格式无效。金额最多八位有效小数，必须在规定范围内。",
  finance_endpoint_missing: "账户币种已移除或删除，请刷新后选择。",
  network: "连接失败，保存结果尚未确认。请重试冻结的原请求。",
  invalid_write_receipt: "服务回执无法核对。请按原请求重试。",
  internal_error: "服务未确认保存结果，请重试冻结的原请求。",
  baseline_required: "请先重建完整恢复基线。",
  sync_protocol_upgrade_required: "请重新载入最新页面；服务要求同步协议 16。",
  unauthorized: "登录已失效或接入已撤销，请重新粘贴访问密钥。未确认操作仍保留。",
  sync_generation_mismatch: "服务已恢复到新世代。请登录后明确重新接入此页面；旧上下文和未确认操作会保留供核对。",
  idempotency_key_reused: "此请求键已用于其他内容，请重新打开表单。",
  use_finance_adjustment: "余额调整必须通过专用入口编辑。",
  money_overflow: "金额超出可表示范围。",
  finance_query_limit: "匹配超过十万笔，未返回部分结果；请缩小日期或筛选范围。",
  bill_rule_conflict: "计划已变化，输入已保留。请载入最新版本。",
  bill_account_conflict: "账户设置已变化，输入已保留。请载入最新版本重新核对。",
  bill_already_processed: "这一期已有处理事实，不能再次确认。请载入最新版本查看。",
  bill_period_immutable: "已处理账期不可改写，请通过关联交易编辑或删除实际账单。",
  bill_not_due: "未来期尚未到期，不能提前确认或跳过。",
  bill_currency_mismatch: "实际账户币种必须与当期计划币种一致。",
  bill_deleted: "计划已删除，未处理期已取消。",
  bill_ended: "计划已结束，不能恢复或修改规则。",
  bill_period_cancelled: "该月份不再有未处理计划。",
  invalid_bill_end: "结束日期不能早于该版规则的首次到期日。需要立即停止时请使用结束计划。",
  bill_query_limit:
    "查询超过1000个计划或十万次候选检查，请指定计划或缩小日期范围；未返回部分结果。",
  bill_plan_limit: "计划规则历史达到256 KiB上限，请结束此计划并创建新计划。",
  invalid_bill_revisions: "计划规则最多256段，请结束此计划并创建新计划。",
};
function failure(code, status = 0) {
  return Object.assign(new Error(errors[code] || code), { code, status });
}
function readMessage(error) {
  return { network: "网络连接中断。", internal_error: "服务器内部错误。",
    invalid_response: "服务器返回的读取响应无效。" }[error.code] || error.message;
}
function status(text, error = false) {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
}
function show(e) {
  if (e.code === "cancelled") return;
  status(e.message, true);
  if ($("editor").open) $("form-error").textContent = e.message;
}

function safe(n) {
  if (!Number.isSafeInteger(n) || n < 0) throw failure("unsafe_sequence");
}

const on = bindErrors(show);
export { failure, readMessage, status, show, safe, on };
