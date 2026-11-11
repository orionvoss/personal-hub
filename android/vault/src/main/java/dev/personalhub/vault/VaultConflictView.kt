package dev.personalhub.vault

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

@Composable
internal fun ConflictView(state: VaultState, model: VaultViewModel, onRewrap: () -> Unit) {
    val conflict = state.conflict ?: return
    val id = conflict.getString("id")
    val version = conflict.optJSONObject("current")?.optLong("version") ?: 0
    var choices by remember(id, version) { mutableStateOf<Map<String, String>>(emptyMap()) }
    var reveals by remember(id, version) { mutableStateOf<Set<String>>(emptySet()) }
    val labels = listOf("title" to "标题", "username" to "用户名", "password" to "密码", "url" to "网址", "note" to "备注", "tags" to "标签", "links" to "关联")
    HorizontalDivider()
    Text("密文冲突核对", style = MaterialTheme.typography.titleLarge)
    Text("共同版本 ${conflict.optLong("base_version")} · 当前版本 $version。比较仅在本机解密。")
    if (conflict.optBoolean("resolved")) Text("此冲突已处理")
    else {
        if (!conflict.optBoolean("base_available")) Text("共同基准不可用。可保留服务器当前值；提交候选前需恢复完整基线。")
        OutlinedButton(onClick = model::keepRemote, enabled = !state.busy) { Text("保留现在的服务器值") }
        if (conflict.getString("entity_id") == "vault-header") {
            Text("不能直接采用旧包装密钥。必须输入当前主密码，读取当前头后重新设置。")
            Button(onClick = onRewrap, enabled = !state.busy && conflict.optBoolean("base_available")) { Text("用当前头重新设置主密码") }
        } else if (!state.unlocked) Text("请先解锁密码库，再重新打开此冲突比较条目。")
        else {
            listOf("base" to "共同旧值", "local" to "本地候选", "remote" to "冲突时服务器值", "current" to "现在服务器值").forEach { (side, title) ->
                val plain = state.comparison[side]
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                        Text(title, style = MaterialTheme.typography.titleMedium)
                        if (plain == null) Text(if (conflict.optJSONObject(side)?.optBoolean("deleted") == true) "已删除" else "不存在或共同基准不可用")
                        else labels.forEach { (field, label) ->
                            Text("$label：" + if (field == "password" && side !in reveals) "••••••••" else plain.get(field).toString())
                            if (field == "password") TextButton(onClick = { model.touch(); reveals = if (side in reveals) reveals - side else reveals + side }) {
                                Text(if (side in reveals) "遮蔽此候选密码" else "显示此候选密码")
                            }
                        }
                    }
                }
            }
            if (conflict.optBoolean("base_available")) {
                val currentDeleted = conflict.optJSONObject("current")?.optBoolean("deleted") == true
                val localDeleted = conflict.optJSONObject("local")?.optBoolean("deleted") == true
                if (!(currentDeleted && localDeleted)) Button(onClick = model::chooseLocal, enabled = !state.busy) {
                    Text(if (currentDeleted) "将本地候选加密为新条目" else if (localDeleted) "按本地候选删除条目" else "采用本地候选并重新加密")
                }
                val local = state.comparison["local"]; val current = state.comparison["current"]
                if (local != null && current != null) {
                    val differing = labels.filter { (field, _) -> local.get(field).toString() != current.get(field).toString() }
                    if (differing.isNotEmpty()) {
                        Text("逐字段明确选择", style = MaterialTheme.typography.titleMedium)
                        differing.forEach { (field, label) ->
                            Text(label)
                            Actions {
                                FilterChip(selected = choices[field] == "local", onClick = { model.touch(); choices = choices + (field to "local") }, label = { Text("本地候选") }, enabled = !state.busy)
                                FilterChip(selected = choices[field] == "current", onClick = { model.touch(); choices = choices + (field to "current") }, label = { Text("现在服务器值") }, enabled = !state.busy)
                            }
                        }
                        Button(onClick = { model.chooseFields(choices) }, enabled = !state.busy && differing.all { choices.containsKey(it.first) }) { Text("加密并提交选择结果") }
                    }
                }
            }
        }
        val decisions = conflict.optJSONArray("decisions")
        if (decisions != null) for (i in 0 until decisions.length()) {
            val decision = decisions.getJSONObject(i)
            if (decision.isNull("status") && model.ownsDecision(decision)) OutlinedButton(onClick = { model.resumeDecision(decision.getString("id")) }, enabled = !state.busy) { Text("继续执行已保存的密文决定") }
        }
    }
    TextButton(onClick = model::closeConflict, enabled = !state.busy) { Text("关闭冲突核对") }
}
