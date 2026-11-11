package dev.personalhub.finance

import android.graphics.Bitmap
import android.view.inputmethod.InputMethodManager
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.json.JSONObject
import java.io.File

/** Real Compose actions against the isolated Rust service. No mocked repository. */
@RunWith(AndroidJUnit4::class)
class FinanceUiTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()
    private val repo get() = (ui.activity.application as Application).repository
    private fun exists(text: String) = ui.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
    private fun revealText(text: String): Boolean {
        if (exists(text)) return true
        return runCatching {
            ui.onNode(hasScrollToNodeAction()).performScrollToNode(hasText(text)); exists(text)
        }.getOrDefault(false)
    }
    private fun waitText(text: String) { ui.waitUntil(90_000) { revealText(text) } }
    private fun click(text: String) {
        val target = hasText(text) and hasClickAction() and isEnabled() and !hasSetTextAction()
        ui.waitUntil(30_000) { revealText(text) && ui.onAllNodes(target).fetchSemanticsNodes().size == 1 }
        ui.onNode(target).performClick()
    }
    private fun clickTag(tag: String) {
        val target = hasTestTag(tag) and isEnabled()
        ui.waitUntil(30_000) { if (ui.onAllNodes(target).fetchSemanticsNodes().size == 1) true else runCatching {
            ui.onNode(hasScrollToNodeAction()).performScrollToNode(hasTestTag(tag))
            ui.onAllNodes(target).fetchSemanticsNodes().size == 1
        }.getOrDefault(false) }
        ui.onNode(target).performClick()
    }
    private fun listText(text: String) {
        ui.waitUntil(30_000) { runCatching {
            ui.onNode(hasScrollToNodeAction()).performScrollToNode(hasText(text)); exists(text)
        }.getOrDefault(false) }
    }
    private fun field(label: String, value: String) {
        val matcher = hasText(label) and hasSetTextAction() and isEnabled()
        ui.waitUntil(30_000) { ui.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty() }
        val node = ui.onNode(matcher)
        runCatching { node.performScrollTo() } // Search fields in AlertDialog have no scroll ancestor.
        node.performTextReplacement(value)
    }
    private fun hideKeyboard() { ui.runOnUiThread { (ui.activity.getSystemService(InputMethodManager::class.java)).hideSoftInputFromWindow(ui.activity.window.decorView.windowToken, 0) }; ui.waitForIdle() }
    private fun login() {
        val args = InstrumentationRegistry.getArguments()
        if (args.getString("hubReattach") == "true") runBlocking {
            val origin = requireNotNull(args.getString("hubOrigin"))
            require(java.net.URI(origin).host == "127.0.0.1")
            repo.login(origin, requireNotNull(args.getString("hubAccessKey")), reattach = true)
        }
        ui.waitUntil(30_000) { exists("登录并同步") || exists("记一笔") }
        if (exists("登录并同步")) {
            val args = InstrumentationRegistry.getArguments()
            field("服务器地址", requireNotNull(args.getString("hubOrigin")))
            field("站点访问密钥", requireNotNull(args.getString("hubAccessKey")))
            hideKeyboard(); click("登录并同步")
        }
        waitText("记一笔")
        ui.waitUntil(90_000) { repo.state.value.baselineReady && !repo.state.value.syncing }
    }
    private fun save() { hideKeyboard(); click("保存到服务器"); ui.waitUntil(90_000) { !exists("保存到服务器") && !repo.state.value.pending }; ui.waitForIdle() }
    private fun screenshot(name: String) {
        hideKeyboard()
        val folder = File(ui.activity.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        File(folder, "$name.png").outputStream().use { requireNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()).compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
    private fun snapshots() = runBlocking { repo.snapshots("finance") }
    private fun createAccount(name: String, currency: String, initial: String = "1") {
        click("账户"); waitText("添加账户"); click("添加账户")
        field("账户名称", name)
        if (currency != "CNY") { hideKeyboard(); click("币种：CNY"); click(currency) }
        field("初始金额", initial)
        save(); listText(name)
    }
    @Test fun dailyMoneyTransferAndDraftRecovery() {
        login()
        val suffix = System.nanoTime().toString().takeLast(8)
        val cny = "UI现金$suffix"; val usd = "UI美元$suffix"
        createAccount(cny, "CNY"); createAccount(usd, "USD")
        screenshot("finance-accounts")
        click("流水"); waitText("记一笔"); click("记一笔")
        field("实际金额", "0.00000001")
        hideKeyboard(); ui.onNode(hasText("账户币种：", substring = true) and hasClickAction()).performClick()
        field("搜索", cny); hideKeyboard(); click("$cny · CNY")
        field("分类", "微额$suffix")
        save(); listText("支出 · 微额$suffix")
        val expense = snapshots().single { it.o("data").s("category") == "微额$suffix" }
        assertEquals("0.00000001", expense.o("data").o("from").s("amount"))
        click("记一笔"); click("转账")
        field("实际付款金额", "0.00000001"); hideKeyboard()
        ui.onNode(hasText("付款账户币种：", substring = true) and hasClickAction()).performClick(); field("搜索", cny); hideKeyboard(); click("$cny · CNY")
        ui.onNode(hasText("收款账户币种：", substring = true) and hasClickAction()).performScrollTo().performClick(); field("搜索", usd); hideKeyboard(); click("$usd · USD")
        field("实际收款金额", "0.00000002"); field("分类", "换汇$suffix")
        screenshot("finance-transfer-editor"); save(); listText("转账 · 换汇$suffix")
        val transfer = snapshots().single { it.o("data").s("category") == "换汇$suffix" }
        assertEquals("0.00000001", transfer.o("data").o("from").s("amount"))
        assertEquals("0.00000002", transfer.o("data").o("to").s("amount"))
        val cnyAccount = snapshots().single { it.o("data").s("name") == cny }
        val usdAccount = snapshots().single { it.o("data").s("name") == usd }
        val cnyBalance = runBlocking { repo.get("/finance/entries/${cnyAccount.s("id")}") }.o("balances").o(cnyAccount.o("data").rows("currencies").single().s("id")).s("exact")
        val usdBalance = runBlocking { repo.get("/finance/entries/${usdAccount.s("id")}") }.o("balances").o(usdAccount.o("data").rows("currencies").single().s("id")).s("exact")
        assertEquals("0.99999998", cnyBalance); assertEquals("1.00000002", usdBalance)
        screenshot("finance-history")
        click("转账 · 换汇$suffix"); waitText("编辑整笔交易")
        field("分类", "未提交$suffix"); hideKeyboard()
        ui.activityRule.scenario.recreate(); waitText("编辑整笔交易")
        ui.onNode(hasText("分类") and hasSetTextAction()).assertTextContains("未提交$suffix")
        click("返回"); waitText("记一笔")
        assertEquals("换汇$suffix", snapshots().single { it.s("id") == transfer.s("id") }.o("data").s("category"))
        ui.onNode(hasText("本机草稿", substring = true) and hasClickAction()).performClick()
        ui.onNodeWithText("转账 ${transfer.o("data").s("date")} 未提交$suffix").performClick()
        ui.onNode(hasText("分类") and hasSetTextAction()).assertTextContains("未提交$suffix")
        ui.onNodeWithText("丢弃本机草稿").performScrollTo().performClick()
        waitText("记一笔")
        click("汇总"); waitText("月份 YYYY-MM"); screenshot("finance-month-summary")
        click("账期"); waitText("新建计划"); screenshot("finance-bill-periods")
    }
    @Test fun budgetBillConfirmationAndAdjustmentMove() {
        login()
        val suffix = System.nanoTime().toString().takeLast(8)
        val accountName = "UI账期账户$suffix"; val targetName = "UI核对账户$suffix"; val planName = "UI明确账期$suffix"
        createAccount(accountName, "CNY", "10")
        createAccount(targetName, "CNY", "20")
        val reference = runBlocking { repo.get("/finance/accounts?limit=100") }.o("reference")
        val today = reference.s("today"); val month = today.take(7)
        click("汇总"); waitText("月份 YYYY-MM")
        ui.waitUntil(30_000) { ui.onAllNodesWithTag("finance-summary:CNY").fetchSemanticsNodes().isNotEmpty() }
        ui.onNode((hasText("设置预算") or hasText("编辑预算")) and hasAnyAncestor(hasTestTag("finance-summary:CNY"))).performScrollTo().performClick()
        field("预算上限", "5"); save()
        val summary = runBlocking { repo.get("/finance/month?month=$month") }
        assertEquals("5", summary.rows("currencies").single { it.s("currency") == "CNY" }.o("budget").o("data").s("limit"))
        screenshot("finance-budget-summary")
        click("账期"); waitText("新建计划"); click("新建计划")
        field("计划名称", planName)
        field("首期月份 YYYY-MM", month)
        field("每月到期日 1–31", today.takeLast(2).toInt().toString())
        hideKeyboard(); ui.onNode(hasText("默认账户：", substring = true) and hasClickAction()).performScrollTo().performClick(); field("搜索", accountName); hideKeyboard(); click("$accountName · CNY")
        field("计划金额", "1"); field("分类", "账期实际$suffix")
        save()
        assertEquals(0, snapshots().count { it.s("kind") == "transaction" && it.o("data").s("category") == "账期实际$suffix" })
        listText(planName); click(planName)
        waitText("核对并确认本期"); click("核对并确认本期")
        field("实际金额", "2"); screenshot("finance-explicit-bill-confirmation"); save()
        val confirmed = snapshots().single { it.s("kind") == "bill_period" && it.o("data").o("terms").s("name") == planName }
        val transactionId = confirmed.o("data").o("handling").s("transaction_id")
        assertEquals("confirmed", confirmed.o("data").o("handling").s("status"))
        assertEquals("2", snapshots().single { it.s("id") == transactionId }.o("data").o("from").s("amount"))
        assertEquals(1, snapshots().count { it.s("kind") == "transaction" && it.o("data").s("category") == "账期实际$suffix" })
        ui.onNode(hasText("状态：", substring = true) and hasClickAction()).performClick(); click("已处理")
        listText(planName); click(planName)
        waitText("打开当前交易")
        ui.onAllNodesWithText("核对并确认本期").assertCountEquals(0)
        screenshot("finance-processed-bill"); click("关闭")
        click("账户"); waitText("添加账户")
        listText(accountName); click(accountName)
        waitText("核对当前余额"); click("核对当前余额")
        field("目标余额（可负）", "7.99999999"); field("备注", "移端验证$suffix"); save()
        val adjustment = snapshots().single { it.o("data").s("kind") == "adjustment" && it.o("data").s("note") == "移端验证$suffix" }
        click("查看账户流水"); waitText("记一笔")
        clickTag("finance-transaction:${adjustment.s("id")}")
        waitText("核对余额")
        ui.onNode(hasText("核对账户币种：", substring = true) and hasClickAction()).performClick(); field("搜索", targetName); hideKeyboard(); click("$targetName · CNY")
        ui.waitUntil(30_000) { ui.onAllNodes(hasText("基准精确余额 20", substring = true)).fetchSemanticsNodes().isNotEmpty() }
        field("目标余额（可负）", "19.99999999"); screenshot("finance-adjustment-move"); save()
        fun balance(name: String): String {
            val account = snapshots().single { it.o("data").s("name") == name }
            return runBlocking { repo.get("/finance/entries/${account.s("id")}") }.o("balances").o(account.o("data").rows("currencies").single().s("id")).s("exact")
        }
        assertEquals("8", balance(accountName)); assertEquals("19.99999999", balance(targetName))
        assertEquals(adjustment.getLong("version") + 1, snapshots().single { it.s("id") == adjustment.s("id") }.getLong("version"))
    }
}
