package dev.personalhub.time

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
import java.io.File

/** Real Android pages, isolated module identity and real Rust business commands. */
@RunWith(AndroidJUnit4::class)
class TimeUiTest {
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
        ui.onNode(target).performScrollTo().performClick()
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
    private fun hideKeyboard() { ui.runOnUiThread { ui.activity.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(ui.activity.window.decorView.windowToken, 0) }; ui.waitForIdle() }
    private fun login() {
        val args = InstrumentationRegistry.getArguments()
        if (args.getString("hubReattach") == "true") runBlocking {
            val origin = requireNotNull(args.getString("hubOrigin"))
            require(java.net.URI(origin).host == "127.0.0.1")
            repo.login(origin, requireNotNull(args.getString("hubAccessKey")), reattach = true)
        }
        ui.waitUntil(30_000) { exists("登录并同步") || exists("新建待办") }
        if (exists("登录并同步")) {
            val args = InstrumentationRegistry.getArguments()
            field("服务器地址", requireNotNull(args.getString("hubOrigin")))
            field("站点访问密钥", requireNotNull(args.getString("hubAccessKey")))
            hideKeyboard(); click("登录并同步")
        }
        waitText("新建待办"); ui.waitUntil(90_000) { repo.state.value.baselineReady && !repo.state.value.syncing }
        click("筛选")
        ui.onNode(hasText("状态：", substring = true) and hasClickAction()).performClick(); click("未完成")
        click("筛选")
    }
    private fun save() { hideKeyboard(); click("保存到服务器"); ui.waitUntil(90_000) { !exists("保存到服务器") && !repo.state.value.pending }; ui.waitForIdle() }
    private fun screenshot(name: String) {
        hideKeyboard(); val folder = File(ui.activity.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        File(folder, "$name.png").outputStream().use { requireNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()).compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
    private fun todos() = runBlocking { repo.snapshots("todo") }
    @Test fun projectsChildrenCompletionAndRepeatIdentity() {
        login()
        val suffix = System.nanoTime().toString().takeLast(8)
        val project = "UI项目$suffix"; val parent = "UI父任务$suffix"; val child = "UI子任务$suffix"; val repeating = "UI重复$suffix"
        click("项目"); waitText("新建项目／时期"); click("新建项目／时期")
        field("标题", project); save(); listText(project)
        screenshot("time-projects")
        val projectId = runBlocking { repo.snapshots("project") }.single { it.o("data").s("title") == project }.s("id")
        click("待办"); waitText("新建待办"); click("新建待办")
        field("标题", parent); hideKeyboard(); click("计划、完成与项目")
        ui.onNode(hasText("主要归属：", substring = true) and hasClickAction()).performScrollTo().performClick(); field("搜索", project); hideKeyboard(); clickTag("time-choice-row:主要归属:$projectId")
        save(); listText(parent)
        val parentSnapshot = todos().single { it.s("title") == parent }
        clickTag("todo-row:${parentSnapshot.s("id")}")
        ui.onNodeWithText("新建子任务").performScrollTo().performClick()
        field("标题", child); save(); listText(child)
        val childSnapshot = todos().single { it.s("title") == child }
        assertEquals(parentSnapshot.s("id"), childSnapshot.o("relations").s("parent_id"))
        assertTrue(childSnapshot.o("relations").s("primary_project_id").isBlank())
        clickTag("todo-completion:${parentSnapshot.s("id")}")
        ui.waitUntil(60_000) { todos().single { it.s("id") == parentSnapshot.s("id") }.optBoolean("completed") }
        assertFalse(todos().single { it.s("id") == childSnapshot.s("id") }.optBoolean("completed"))
        screenshot("time-todos")
        click("重复"); waitText("新建系列"); click("新建系列")
        field("标题", repeating); save(); listText(repeating)
        screenshot("time-recurring-series")
        val series = runBlocking { repo.snapshots("todo_series") }.single { it.o("data").s("title") == repeating }
        val date = series.o("data").s("start_date")
        val occurrenceId = TimeRules.occurrenceId(series.s("id"), date)
        click("待办"); waitText("新建待办")
        clickTag("occurrence-complete:$occurrenceId")
        ui.waitUntil(60_000) { todos().any { it.s("id") == occurrenceId && it.optBoolean("completed") } }
        click("刷新"); ui.waitUntil(60_000) { !repo.state.value.syncing }
        assertEquals(1, todos().count { it.s("id") == occurrenceId })
        assertEquals(series.s("id"), todos().single { it.s("id") == occurrenceId }.o("source").s("series_id"))
        click("日历"); waitText("新建事件"); click("新建事件")
        field("标题", "UI事件$suffix"); save(); listText("UI事件$suffix")
        screenshot("time-calendar")
        click("UI事件$suffix"); field("描述", "界面重建保留$suffix"); hideKeyboard()
        ui.activityRule.scenario.recreate(); waitText("日历事件")
        ui.onNode(hasText("描述") and hasSetTextAction()).assertTextContains("界面重建保留$suffix")
        screenshot("time-event-editor")
        ui.onNodeWithText("丢弃这份本机草稿").performScrollTo().performClick()
        listText("新建事件")
    }
    @Test fun calendarMultiplePlansAndPreciseCompletion() {
        login()
        val suffix = System.nanoTime().toString().takeLast(8)
        val title = "UI多时段$suffix"; val eventTitle = "UI定时事件$suffix"
        val today = runBlocking { repo.get("/todos?status=all&time_zone=Asia%2FHong_Kong") }.o("reference").s("today")
        click("新建待办"); field("标题", title); hideKeyboard(); click("计划、完成与项目")
        ui.onNodeWithText("添加执行时段").performScrollTo().performClick()
        field("开始时刻", "${today}T01:00:00.123456789Z")
        field("结束时刻", "${today}T02:00:00.123456789Z")
        ui.onNodeWithText("添加执行时段").performScrollTo().performClick()
        fun fieldAt(label: String, index: Int, value: String) {
            val matcher = hasText(label) and hasSetTextAction() and isEnabled()
            ui.waitUntil(30_000) { ui.onAllNodes(matcher).fetchSemanticsNodes().size > index }
            ui.onAllNodes(matcher)[index].performScrollTo().performTextReplacement(value)
        }
        fieldAt("开始时刻", 1, "${today}T03:00:00.987654321Z")
        fieldAt("结束时刻", 1, "${today}T04:00:00.987654321Z")
        hideKeyboard()
        ui.onNode(isToggleable() and hasAnySibling(hasText("已完成"))).performScrollTo().performClick()
        field("实际完成时间（留空表示未记录）", "${today}T04:01:02.123456789Z")
        screenshot("time-multiple-plan-editor"); save()
        val task = todos().single { it.s("title") == title }
        assertTrue(task.optBoolean("completed"))
        assertEquals("${today}T04:01:02.123456789Z", task.s("completed_at"))
        assertEquals("${today}T01:00:00.123456789Z", task.o("plan").s("start_at"))
        assertEquals("${today}T03:00:00.987654321Z", task.rows("extra_plans").single().s("start_at"))
        click("筛选"); ui.onNode(hasText("状态：", substring = true) and hasClickAction()).performClick(); click("已完成")
        clickTag("todo-completion:${task.s("id")}")
        ui.waitUntil(60_000) { !todos().single { it.s("id") == task.s("id") }.optBoolean("completed") }
        val cancelled = todos().single { it.s("id") == task.s("id") }
        assertTrue(cancelled.s("completed_at").isBlank())
        assertEquals(task.o("plan").toString(), cancelled.o("plan").toString())
        assertEquals(task.optJSONArray("extra_plans").toString(), cancelled.optJSONArray("extra_plans").toString())
        click("日历"); waitText("新建事件"); click("新建事件"); field("标题", eventTitle)
        hideKeyboard(); ui.onNode(isToggleable() and hasAnySibling(hasText("全天事件"))).performScrollTo().performClick()
        field("开始时刻", "${today}T05:00:00.123456789Z")
        field("结束时刻", "${today}T06:00:00.123456789Z")
        screenshot("time-timed-event-editor"); save(); listText(eventTitle)
        val event = runBlocking { repo.snapshots("event") }.single { it.o("data").s("title") == eventTitle }
        assertEquals("${today}T05:00:00.123456789Z", event.o("data").o("time").s("start_at"))
        val calendar = runBlocking { repo.get("/events?start_date=$today&end_date=${java.time.LocalDate.parse(today).plusDays(1)}&time_zone=Asia%2FHong_Kong") }
        assertEquals(2, calendar.rows("todo_plans").count { it.s("id") == task.s("id") })
        screenshot("time-calendar-execution-projections")
    }
}
