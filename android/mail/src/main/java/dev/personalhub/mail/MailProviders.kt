package dev.personalhub.mail

import java.net.URI

internal fun mailProviderName(provider: String) = when (provider) {
    "graph" -> "Outlook"
    "gmail" -> "Gmail"
    "hosted" -> "自建域名邮箱"
    "cloud_mail" -> "cloud-mail"
    else -> "未知来源"
}

internal fun isMailAuthorizationReturn(value: String?): Boolean = runCatching {
    val uri = URI(value ?: return false)
    uri.scheme == "dev.personalhub.mail" && uri.host == "oauth" && uri.path == "/complete" &&
        uri.rawUserInfo == null && uri.port == -1 && uri.fragment == null
}.getOrDefault(false)

internal fun gmailDestinationDescription(remoteId: String): String = when (remoteId) {
    "ALL_MAIL" -> "从 Gmail 收件箱移除，保留邮件及其他标签。"
    "INBOX" -> "移出垃圾箱并添加 Gmail 收件箱标签；保留其他标签。"
    "TRASH" -> "移入 Gmail 垃圾箱，遵循 Gmail 的垃圾箱保留规则。"
    "SPAM" -> "标记为 Gmail 垃圾邮件并移出收件箱。"
    else -> "添加所选 Gmail 标签，保留已有的其他标签。"
}

internal fun gmailCanChooseDestination(remoteId: String) = remoteId in setOf("ALL_MAIL", "INBOX", "TRASH", "SPAM") || remoteId.startsWith("Label_")
