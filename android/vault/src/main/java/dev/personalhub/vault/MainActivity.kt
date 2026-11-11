package dev.personalhub.vault

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.personalhub.shared.HubRepository
import dev.personalhub.shared.HubShell

class Application : android.app.Application() {
    val repository by lazy { HubRepository(this, "vault") }
}
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val repository = (application as Application).repository
        setContent { HubShell(repository, "密码库") { VaultApp(repository) } }
    }
}
