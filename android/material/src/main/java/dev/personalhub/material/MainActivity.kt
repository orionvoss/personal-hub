package dev.personalhub.material

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.personalhub.shared.HubRepository
import dev.personalhub.shared.HubShell

class Application : android.app.Application() {
    val repository by lazy { HubRepository(this, "material") }
}
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val repository = (application as Application).repository
        setContent { HubShell(repository, "资料") { MaterialApp(repository) } }
    }
}
