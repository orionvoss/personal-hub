package dev.personalhub.time

import android.app.DatePickerDialog
import android.app.TimePickerDialog
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import java.time.*

internal val LocalTimeEditingEnabled = staticCompositionLocalOf { true }

@Composable internal fun TimeField(label: String, value: String, change: (String) -> Unit, focus: Boolean = false, enabled: Boolean = true, multiline: Boolean = false, number: Boolean = false) {
    val requester = remember { FocusRequester() }
    val editable = enabled && LocalTimeEditingEnabled.current
    OutlinedTextField(value, change, label = { Text(label) }, enabled = editable, singleLine = !multiline,
        keyboardOptions = KeyboardOptions(keyboardType = if (number) KeyboardType.Number else KeyboardType.Text), minLines = if (multiline) 2 else 1,
        modifier = Modifier.fillMaxWidth().focusRequester(requester))
    LaunchedEffect(focus, editable) { if (focus && editable) requester.requestFocus() }
}

@Composable internal fun TimeChoice(label: String, current: String, options: List<Pair<String, String>>, choose: (String) -> Unit, enabled: Boolean = true) {
    var show by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    OutlinedButton({ show = true }, Modifier.fillMaxWidth(), enabled = enabled && LocalTimeEditingEnabled.current) { Text("$label：${options.firstOrNull { it.first == current }?.second ?: "未选择"}", Modifier.weight(1f)); Text("⌄") }
    if (show) AlertDialog(onDismissRequest = { show = false }, title = { Text(label) }, text = {
        Column {
            TimeField("搜索", query, { query = it })
            LazyColumn(Modifier.heightIn(max = 350.dp)) {
                items(options.filter { it.second.contains(query, true) }, key = { it.first }) { option ->
                    Row(Modifier.fillMaxWidth().testTag("time-choice-row:$label:${option.first}").clickable { choose(option.first); show = false }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(current == option.first, { choose(option.first); show = false }); Text(option.second)
                    }
                }
            }
        }
    }, confirmButton = { TextButton({ show = false }) { Text("关闭") } })
}

@Composable internal fun TimeDate(label: String, value: String, change: (String) -> Unit, enabled: Boolean = true) {
    val context = LocalContext.current
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.weight(1f)) { TimeField(label, value, change, enabled = enabled) }
        TextButton({
            val d = runCatching { LocalDate.parse(value) }.getOrElse { LocalDate.now() }
            DatePickerDialog(context, { _, y, m, day -> change(LocalDate.of(y, m + 1, day).toString()) }, d.year, d.monthValue - 1, d.dayOfMonth).show()
        }, enabled = enabled && LocalTimeEditingEnabled.current) { Text("日期") }
    }
}

@Composable internal fun TimeMoment(label: String, value: String, zone: String, change: (String) -> Unit) {
    val context = LocalContext.current
    var candidates by remember { mutableStateOf<List<String>>(emptyList()) }
    var error by remember { mutableStateOf<String?>(null) }
    Column {
        TimeField(label, value, change)
        TextButton({
            try {
                val zoneId = ZoneId.of(zone)
                val initial = runCatching { OffsetDateTime.parse(value).atZoneSameInstant(zoneId) }.getOrElse { ZonedDateTime.now(zoneId) }
                DatePickerDialog(context, { _, y, m, d ->
                    TimePickerDialog(context, { _, h, minute ->
                        try {
                            val found = TimeRules.localCandidates(LocalDateTime.of(y, m + 1, d, h, minute), zone)
                            if (found.size == 1) change(found.first()) else candidates = found
                            error = null
                        } catch (e: Exception) { error = e.message }
                    }, initial.hour, initial.minute, true).show()
                }, initial.year, initial.monthValue - 1, initial.dayOfMonth).show()
            } catch (e: Exception) { error = e.message }
        }) { Text("按 $zone 选择日期和时间") }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
    if (candidates.isNotEmpty()) AlertDialog(onDismissRequest = { candidates = emptyList() }, title = { Text("选择实际时区偏移") }, text = {
        Column { Text("这个本地时刻出现两次，请明确选择。")
            candidates.forEach { candidate -> TextButton({ change(candidate); candidates = emptyList() }) { Text(candidate) } }
        }
    }, confirmButton = { TextButton({ candidates = emptyList() }) { Text("取消") } })
}

@Composable internal fun TimeToggle(label: String, checked: Boolean, change: (Boolean) -> Unit, enabled: Boolean = true) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) { Text(label, Modifier.weight(1f)); Switch(checked, change, enabled = enabled && LocalTimeEditingEnabled.current) }
}

@Composable internal fun TimeEditorFrame(title: String, dismiss: () -> Unit, writable: Boolean, busy: Boolean, save: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
                Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) { TextButton(dismiss) { Text("返回") }; Text(title, style = MaterialTheme.typography.titleLarge) }
                HorizontalDivider()
                CompositionLocalProvider(LocalTimeEditingEnabled provides !busy) {
                    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp), content = content)
                }
                HorizontalDivider()
                Button(save, enabled = writable && !busy, modifier = Modifier.fillMaxWidth().padding(12.dp)) { Text(if (busy) "保存中…" else "保存到服务器") }
            }
        }
    }
}

internal fun shortMoment(value: String, zone: String): String = runCatching {
    val time = OffsetDateTime.parse(value).atZoneSameInstant(ZoneId.of(zone))
    java.time.format.DateTimeFormatter.ofPattern("MM-dd HH:mm").format(time)
}.getOrDefault(value)
