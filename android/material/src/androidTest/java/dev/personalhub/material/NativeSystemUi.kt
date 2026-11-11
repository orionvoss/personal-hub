package dev.personalhub.material

import android.accessibilityservice.AccessibilityServiceInfo
import android.graphics.Rect
import android.graphics.Bitmap
import java.io.File
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry

/** Platform-only control of actual system UI; no mocked picker or intent result. */
internal class NativeSystemUi {
    private val automation get() = InstrumentationRegistry.getInstrumentation().uiAutomation
    init {
        val info = automation.serviceInfo
        info.flags = info.flags or AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        automation.serviceInfo = info
    }
    val packageName: String get() = automation.rootInActiveWindow?.packageName?.toString().orEmpty()
    fun find(predicate: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        fun scan(node: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (node.isVisibleToUser && predicate(node)) return node
            for (index in 0 until node.childCount) node.getChild(index)?.let { child -> scan(child)?.let { return it } }
            return null
        }
        return automation.rootInActiveWindow?.let(::scan)
    }
    fun waitNode(timeout: Long = 10000, predicate: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        val deadline = SystemClock.uptimeMillis() + timeout
        do { find(predicate)?.let { return it }; SystemClock.sleep(80) } while (SystemClock.uptimeMillis() < deadline)
        return null
    }
    fun findText(regex: Regex) = find { regex.matches(it.text?.toString().orEmpty()) }
    fun waitText(regex: Regex, timeout: Long = 10000) = waitNode(timeout) { regex.matches(it.text?.toString().orEmpty()) }
    fun waitPackage(vararg names: String, timeout: Long = 10000): Boolean {
        val deadline = SystemClock.uptimeMillis() + timeout
        do { if (packageName in names) return true; SystemClock.sleep(80) } while (SystemClock.uptimeMillis() < deadline)
        return false
    }
    fun click(node: AccessibilityNodeInfo) {
        var target: AccessibilityNodeInfo? = node
        while (target != null) {
            if (target.isEnabled && target.isClickable && target.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return
            target = target.parent
        }
        val bounds = Rect(); node.getBoundsInScreen(bounds)
        check(!bounds.isEmpty) { "System UI target has no visible bounds" }
        val time = SystemClock.uptimeMillis()
        val down = MotionEvent.obtain(time, time, MotionEvent.ACTION_DOWN, bounds.centerX().toFloat(), bounds.centerY().toFloat(), 0)
        val up = MotionEvent.obtain(time, time + 50, MotionEvent.ACTION_UP, bounds.centerX().toFloat(), bounds.centerY().toFloat(), 0)
        try {
            down.source = InputDevice.SOURCE_TOUCHSCREEN; up.source = InputDevice.SOURCE_TOUCHSCREEN
            check(automation.injectInputEvent(down, true)); check(automation.injectInputEvent(up, true))
        } finally { down.recycle(); up.recycle() }
    }
    fun setText(node: AccessibilityNodeInfo, value: String) {
        check(node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, value) })) { "System filename text action failed" }
    }
    fun downloads() {
        val pattern = Regex("show roots|显示根目录|显示位置|显示导航栏|open navigation drawer", RegexOption.IGNORE_CASE)
        val drawer = find { pattern.matches(it.contentDescription?.toString().orEmpty()) }
        drawer?.let(::click)
        waitText(Regex("downloads|下载", RegexOption.IGNORE_CASE), 5000)?.let(::click)
        SystemClock.sleep(150)
    }
    fun chooseDocument(name: String) {
        check(waitPackage("com.android.documentsui")) { "Real DocumentsUI did not open" }
        var file = waitText(Regex(Regex.escape(name)), 3000)
        if (file == null) { downloads(); file = waitText(Regex(Regex.escape(name))) }
        click(checkNotNull(file) { "Synthetic file was not visible in real DocumentsUI" })
    }
    private fun diagnostic(name: String, selected: AccessibilityNodeInfo? = null) {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val dir = File(context.getExternalFilesDir(null), "diagnostics").apply { mkdirs() }
        val filename = "$name-${SystemClock.uptimeMillis()}"
        val output = StringBuilder("active package: $packageName\n")
        fun describe(node: AccessibilityNodeInfo): String {
            val bounds = Rect(); node.getBoundsInScreen(bounds)
            fun clean(value: CharSequence?) = value?.toString()?.replace("\n", "\\n").orEmpty()
            return "class=${node.className} id=${node.viewIdResourceName} text=${clean(node.text)} desc=${clean(node.contentDescription)} enabled=${node.isEnabled} clickable=${node.isClickable} visible=${node.isVisibleToUser} bounds=$bounds"
        }
        selected?.let { output.append("SELECTED SAVE TARGET: ").append(describe(it)).append('\n') }
        var count = 0
        fun visit(node: AccessibilityNodeInfo, depth: Int) {
            if (depth > 30 || count++ > 2000) return
            output.append(" ".repeat(depth)).append(describe(node)).append('\n')
            for (index in 0 until node.childCount) node.getChild(index)?.let { visit(it, depth + 1) }
        }
        automation.rootInActiveWindow?.let { visit(it, 0) }
        File(dir, "$filename.txt").writeText(output.toString())
        automation.takeScreenshot()?.let { bitmap ->
            try { File(dir, "$filename.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
        }
    }
    fun saveDocument(name: String) {
        check(waitPackage("com.android.documentsui")) { "Real create-document UI did not open" }
        downloads()
        val field = checkNotNull(waitNode { it.className?.toString() == "android.widget.EditText" }) { "System filename field unavailable" }
        setText(field, name)
        // container_save includes the whole filename footer, so it must never be treated as the Save button.
        val save = waitNode { it.isEnabled && (Regex("save|保存", RegexOption.IGNORE_CASE).matches(it.text?.toString().orEmpty()) || Regex("save|保存", RegexOption.IGNORE_CASE).matches(it.contentDescription?.toString().orEmpty())) }
        diagnostic("documents-before-save", save)
        click(checkNotNull(save) { "System save button unavailable; inspect the DocumentsUI diagnostic" })
        val app = InstrumentationRegistry.getInstrumentation().targetContext.packageName
        if (!waitPackage(app, timeout = 10000)) {
            diagnostic("documents-save-not-returned")
            error("Create-document did not return to $app; active package is $packageName; see externalFiles/diagnostics")
        }
    }
    fun back() {
        // The platform shell supplies a complete real input event (time, device and source).
        shell("input keyevent KEYCODE_BACK")
    }
    fun shell(command: String): String = ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command)).bufferedReader().use { it.readText() }
}
