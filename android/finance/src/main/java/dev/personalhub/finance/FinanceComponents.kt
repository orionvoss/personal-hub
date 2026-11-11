package dev.personalhub.finance

import android.app.DatePickerDialog
import android.app.TimePickerDialog
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import org.json.JSONObject
import java.time.LocalDate
import java.time.LocalTime

internal val LocalFinanceEditingEnabled = staticCompositionLocalOf { true }

@Composable internal fun FinanceField(label: String, value: String, change: (String) -> Unit, number: Boolean = false, enabled: Boolean = true, focus: Boolean = false, multiline: Boolean = false) {
    val request = remember { FocusRequester() }
    val editable = enabled && LocalFinanceEditingEnabled.current
    OutlinedTextField(value, change, label = { Text(label) }, enabled = editable, singleLine = !multiline,
        keyboardOptions = KeyboardOptions(keyboardType = if (number) KeyboardType.Decimal else KeyboardType.Text),
        modifier = Modifier.fillMaxWidth().focusRequester(request), minLines = if (multiline) 2 else 1)
    LaunchedEffect(focus, editable) { if (focus && editable) request.requestFocus() }
}

@Composable internal fun FinanceChoice(label: String, current: String, options: List<Pair<String, String>>, choose: (String) -> Unit, enabled: Boolean = true) {
    var show by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    OutlinedButton({ show = true }, enabled = enabled && LocalFinanceEditingEnabled.current, modifier = Modifier.fillMaxWidth()) {
        Text("$label：${options.firstOrNull { it.first == current }?.second ?: "请选择"}", Modifier.weight(1f)); Text("⌄")
    }
    if (show) AlertDialog(onDismissRequest = { show = false }, title = { Text(label) }, text = {
        Column {
            FinanceField("搜索", query, { query = it })
            LazyColumn(Modifier.heightIn(max = 360.dp)) {
                items(options.filter { it.second.contains(query, true) }, key = { it.first }) { item ->
                    Row(Modifier.fillMaxWidth().clickable { choose(item.first); show = false }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(current == item.first, { choose(item.first); show = false }); Text(item.second)
                    }
                }
            }
        }
    }, confirmButton = { TextButton({ show = false }) { Text("关闭") } })
}

@Composable internal fun FinanceDate(label: String, value: String, change: (String) -> Unit, enabled: Boolean = true) {
    val context = LocalContext.current
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.weight(1f)) { FinanceField(label, value, change, enabled = enabled) }
        TextButton(onClick = {
            val d = runCatching { LocalDate.parse(value) }.getOrElse { LocalDate.now() }
            DatePickerDialog(context, { _, y, m, day -> change(LocalDate.of(y, m + 1, day).toString()) }, d.year, d.monthValue - 1, d.dayOfMonth).show()
        }, enabled = enabled && LocalFinanceEditingEnabled.current) { Text("日期") }
    }
}

@Composable internal fun FinanceTime(value: String, change: (String) -> Unit) {
    val context = LocalContext.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { FinanceField("分钟时间", value, change) }
        TextButton({
            val time = runCatching { LocalTime.parse(value) }.getOrElse { LocalTime.now() }
            TimePickerDialog(context, { _, h, m -> change("%02d:%02d".format(h, m)) }, time.hour, time.minute, true).show()
        }) { Text("时间") }
    }
}

@Composable internal fun MoneyField(label: String, value: String, change: (String) -> Unit, focus: Boolean = false) {
    var calculator by rememberSaveable { mutableStateOf(false) }
    Column {
        FinanceField(label, value, change, number = true, focus = focus)
        TextButton({ calculator = true }, enabled = LocalFinanceEditingEnabled.current) { Text("打开计算器") }
    }
    if (calculator) Calculator(value, { calculator = false }) { change(it); calculator = false }
}

@Composable private fun Calculator(initial: String, dismiss: () -> Unit, accept: (String) -> Unit) {
    var value by rememberSaveable { mutableStateOf(initial) }
    var error by remember { mutableStateOf<String?>(null) }
    val feedback = LocalHapticFeedback.current
    AlertDialog(onDismissRequest = dismiss, title = { Text("精确金额计算器") }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            FinanceField("算式", value, { value = it; error = null }, number = true)
            listOf(listOf("7", "8", "9", "÷"), listOf("4", "5", "6", "×"), listOf("1", "2", "3", "−"), listOf("0", ".", "⌫", "+")).forEach { keys ->
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    keys.forEach { key -> OutlinedButton({
                        feedback.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        value = when (key) { "⌫" -> value.dropLast(1); "−" -> value + "-"; else -> value + key }; error = null
                    }, Modifier.weight(1f), contentPadding = PaddingValues(2.dp)) { Text(key) } }
                }
            }
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Text("保留最多八位小数，不自动舍入。", style = MaterialTheme.typography.bodySmall)
        }
    }, confirmButton = { Button({ try { accept(ExactMoney.calculate(value)) } catch (e: Exception) { error = e.message ?: "请检查算式" } }) { Text("使用金额") } },
        dismissButton = { TextButton(dismiss) { Text("取消") } })
}

@Composable internal fun FinanceEditorFrame(title: String, dismiss: () -> Unit, enabled: Boolean, busy: Boolean, save: () -> Unit, again: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(dismiss) { Text("返回") }; Text(title, style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                }
                HorizontalDivider()
                CompositionLocalProvider(LocalFinanceEditingEnabled provides !busy) {
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp), content = content)
                }
                HorizontalDivider()
                Row(Modifier.fillMaxWidth().padding(12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(save, Modifier.weight(1f), enabled = enabled && !busy) { Text(if (busy) "保存中…" else "保存到服务器") }
                    if (again != null) OutlinedButton(again, Modifier.weight(1f), enabled = enabled && !busy) { Text("保存并继续") }
                }
            }
        }
    }
}

@Composable internal fun FinanceToggle(label: String, checked: Boolean, change: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) { Text(label, Modifier.weight(1f)); Switch(checked, change, enabled = LocalFinanceEditingEnabled.current) }
}

internal fun amountLabel(value: JSONObject, field: String) = value.optJSONObject(field)?.s("exact")?.let { runCatching { ExactMoney.readable(it) }.getOrDefault(it) } ?: "—"
