package dev.personalhub.time

import java.security.MessageDigest
import java.time.*

object TimeRules {
    fun date(text: String): LocalDate {
        require(Regex("[0-9]{4}-[0-9]{2}-[0-9]{2}").matches(text)) { "日期格式为 YYYY-MM-DD" }
        return LocalDate.parse(text).also { require(it.year in 1..9999) { "日期超出范围" } }
    }
    fun instant(text: String): Instant {
        require(Regex("[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\\.[0-9]{1,9})?(Z|[+-][0-9]{2}:[0-9]{2})").matches(text)) { "请输入带时区偏移的 RFC3339 时间" }
        require(!text.endsWith("-00:00")) { "时间偏移不能未知" }
        return OffsetDateTime.parse(text).toInstant().also { require(it.atOffset(ZoneOffset.UTC).year in 1..9999) }
    }
    fun localCandidates(local: LocalDateTime, zone: String): List<String> {
        val id = ZoneId.of(zone)
        val offsets = id.rules.getValidOffsets(local)
        require(offsets.isNotEmpty()) { "这个本地时间处于夏令时缺口，请选择其他时间" }
        return offsets.map { java.time.format.DateTimeFormatter.ofPattern("uuuu-MM-dd'T'HH:mm:ssXXX").format(local.atOffset(it)) }
            .sortedBy { OffsetDateTime.parse(it).toInstant() }
    }
    fun interval(start: String, end: String, zone: String) {
        ZoneId.of(zone)
        require(instant(end) > instant(start)) { "结束时间必须晚于开始时间" }
    }
    fun occurrenceId(seriesId: String, date: String): String {
        date(date)
        return MessageDigest.getInstance("SHA-256")
            .digest("personal-hub:todo-occurrence:v1\u0000$seriesId\u0000$date".toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it.toInt() and 255) }
    }
}
