package dev.personalhub.mail

import android.os.Bundle
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import dev.personalhub.shared.HubRepository
import dev.personalhub.shared.HubShell

class Application : android.app.Application() {
    val repository by lazy { HubRepository(this, "mail") }
}
class MainActivity : ComponentActivity() {
    internal var authorizationReturn by mutableIntStateOf(0)
        private set
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val repository = (application as Application).repository
        acceptAuthorizationReturn(intent)
        setContent { HubShell(repository, "邮件") { MailApp(repository, authorizationReturn) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        acceptAuthorizationReturn(intent)
    }

    private fun acceptAuthorizationReturn(intent: Intent?) {
        // The link is only a request to reread authenticated state, never proof of authorization.
        if (intent?.action == Intent.ACTION_VIEW && isMailAuthorizationReturn(intent.dataString)) authorizationReturn++
    }
}
