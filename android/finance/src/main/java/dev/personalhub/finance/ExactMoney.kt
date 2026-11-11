package dev.personalhub.finance

import java.math.BigDecimal
import java.math.BigInteger
import java.math.RoundingMode
import java.security.MessageDigest

/** Wire values are decimal strings. Display text never becomes an editable source. */
object ExactMoney {
    val currencies = listOf("CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD")
    private val pattern = Regex("[+-]?[0-9]+(\\.[0-9]+)?")
    fun units(text: String): Long {
        require(text.length <= 128 && pattern.matches(text)) { "请输入普通十进制金额，不含空格或指数" }
        val scaled = try { BigDecimal(text).movePointRight(8).toBigIntegerExact() }
        catch (_: ArithmeticException) { throw IllegalArgumentException("金额最多保留八位有效小数") }
        require(scaled.bitLength() <= 63) { "金额超出八位整数范围" }
        return scaled.toLong()
    }
    fun canonical(text: String): String = decimal(BigInteger.valueOf(units(text)))
    fun decimal(units: BigInteger): String = BigDecimal(units, 8).stripTrailingZeros().toPlainString()
    fun readable(text: String): String = BigDecimal(canonical(text)).let {
        if (it.scale() < 2) it.setScale(2).toPlainString() else it.toPlainString()
    }
    fun positive(text: String): String = canonical(text).also { require(units(it) > 0) { "实际金额必须大于零" } }
    fun calculate(input: String): String {
        val text = input.replace('×', '*').replace('÷', '/').replace(" ", "")
        require(text.length <= 256) { "算式过长" }
        var p = 0
        fun number(): BigDecimal {
            val start = p
            if (p < text.length && text[p] in "+-") p++
            while (p < text.length && (text[p].isDigit() || text[p] == '.')) p++
            require(p > start) { "请检查算式" }
            return text.substring(start, p).toBigDecimalOrNull() ?: error("请检查金额")
        }
        fun term(): BigDecimal {
            var n = number()
            while (p < text.length && text[p] in "*/") {
                val op = text[p++]
                val next = number()
                n = if (op == '*') n.multiply(next) else n.divide(next, 8, RoundingMode.UNNECESSARY)
            }
            return n
        }
        var n = term()
        while (p < text.length && text[p] in "+-") {
            val op = text[p++]
            val next = term()
            n = if (op == '+') n.add(next) else n.subtract(next)
        }
        require(p == text.length) { "请检查算式" }
        return canonical(n.stripTrailingZeros().toPlainString())
    }
}

internal fun billIdentity(planId: String, month: String, transaction: Boolean = false): String {
    val domain = if (transaction) "bill-transaction-v1" else "bill-period-v1"
    return MessageDigest.getInstance("SHA-256").digest("$domain\u0000$planId\u0000$month".toByteArray(Charsets.UTF_8))
        .joinToString("") { "%02x".format(it.toInt() and 255) }
}
