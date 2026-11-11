package dev.personalhub.mail

/** Presentation only; the original error and operation state remain in the receipt. */
internal fun mailErrorText(code: String): String = when (code) {
    "mail_remote_unavailable", "mail_source_unavailable" -> "暂时无法确认原邮箱的结果，请保留操作并同步核对。"
    "mail_execution_interrupted", "mail_server_stopping", "mail_shutdown_failed" -> "执行被中断，请先核对原邮箱结果，再决定后续操作。"
    "mail_authorization_required", "mail_remote_unauthorized", "mail_account_not_authorized" -> "邮箱授权已失效，请重新授权后核对。"
    "mail_invalid_credentials" -> "来源登录信息不正确，请核对邮箱和密码。"
    "mail_invalid_authorization_state", "mail_authorization_changed", "mail_authorization_code_invalid" -> "本次授权已失效，请重新发起授权。"
    "mail_source_changed", "mail_account_changed" -> "原邮箱内容或账户已变化，请先比较并核对。"
    "mail_account_not_ready", "mail_account_unavailable" -> "邮箱尚未连接，请先检查授权和启用状态。"
    "mail_account_busy" -> "此邮箱正在执行其他任务，请稍后核对结果。"
    "mail_remote_rate_limited" -> "原邮箱暂时限制请求，请稍后再核对。"
    "mail_remote_rejected", "mail_remote_forbidden", "mail_authorization_denied" -> "原邮箱拒绝了本次请求，请核对账户权限和内容。"
    "mail_capability_unavailable" -> "此邮箱来源不支持这项操作。"
    "mail_remote_not_found", "mail_folder_not_found" -> "来源邮件或文件夹已不可用，请同步后核对。"
    "mail_remote_attachment_too_large", "mail_remote_attachment_limit" -> "附件超过来源支持的大小或数量，请调整后再明确操作。"
    "mail_attachment_size_mismatch", "mail_invalid_attachment" -> "附件内容未通过校验，已保留现有副本。"
    "mail_remote_batch_limit", "mail_remote_page_limit", "mail_remote_account_limit" -> "本次来源数据超过支持范围，未标记为完整同步。"
    "mail_invalid_remote_response", "mail_invalid_remote_timestamp", "mail_remote_pagination_stalled" -> "原邮箱返回的内容无法完整核验，已保留现有副本。"
    "mail_send_already_queued" -> "这份草稿版本已经有发送任务，请先到操作页核对。"
    else -> "本次操作未完成，请保留现有内容并核对来源邮箱状态。"
}

internal fun mailPhaseText(phase: String): String = when (phase) {
    "initial" -> "等待执行"
    "preparing" -> "正在准备来源操作"
    "remote_draft" -> "正在保存原邮箱草稿"
    "attachments" -> "正在处理附件"
    "dispatch" -> "正在向原邮箱提交"
    "accepted" -> "原邮箱已接受请求"
    "done" -> "本次执行阶段结束"
    else -> "正在处理"
}
