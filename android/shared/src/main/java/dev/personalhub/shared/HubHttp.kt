package dev.personalhub.shared

import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.Proxy
import java.net.URI
import java.net.URL

internal data class ConnectionInfo(
    val origin: String, val clientId: String, val clientSecret: String,
    val token: String = "", val generation: String = ""
) {
    val contextId: String get() = "$clientId:$generation"
    fun toJson() = json("origin" to origin, "clientId" to clientId, "clientSecret" to clientSecret, "token" to token, "generation" to generation)
    companion object {
        fun parse(o: JSONObject) = ConnectionInfo(o.getString("origin"), o.getString("clientId"), o.getString("clientSecret"), o.getString("token"), o.getString("generation"))
    }
}
internal class HubHttp {
    companion object {
        fun origin(value: String): String {
            val u = try { URI(value.trim()) } catch (_: Exception) { throw HubException("invalid_origin") }
            val local = u.host in setOf("127.0.0.1", "localhost", "::1", "[::1]")
            if (u.scheme != "https" && !(u.scheme == "http" && local)) throw HubException("https_required")
            if (u.host.isNullOrEmpty() || u.rawUserInfo != null || u.rawQuery != null || u.rawFragment != null ||
                (!u.path.isNullOrEmpty() && u.path != "/")) throw HubException("invalid_origin")
            return "${u.scheme}://${u.rawAuthority}"
        }
    }
    fun jsonRequest(context: ConnectionInfo, path: String, method: String = "GET", body: String? = null,
                    discovery: Boolean = false, login: Boolean = false): JSONObject {
        val bytes = request(context, path, method, body?.toByteArray(Charsets.UTF_8), "application/json", discovery, login)
        return try { JSONObject(bytes.toString(Charsets.UTF_8)) } catch (_: Exception) { throw HubException("invalid_response") }
    }
    fun request(context: ConnectionInfo, path: String, method: String, body: ByteArray? = null,
                contentType: String = "application/octet-stream", discovery: Boolean = false, login: Boolean = false): ByteArray {
        require(path.startsWith("/") && !path.startsWith("//") && !path.contains('#') && !path.contains('\r') && !path.contains('\n'))
        val connection = URL(context.origin + path).openConnection(Proxy.NO_PROXY) as HttpURLConnection
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 12000
        connection.readTimeout = 45000
        connection.requestMethod = method
        connection.useCaches = false
        connection.setRequestProperty("Accept", "application/json")
        connection.setRequestProperty("Origin", context.origin)
        if (login) connection.setRequestProperty("X-Personal-Hub-Login", "1")
        else {
            if (context.token.isEmpty()) throw HubException("unauthorized", 401)
            connection.setRequestProperty("Authorization", "Bearer ${context.token}")
        }
        if (!discovery && !login) {
            connection.setRequestProperty("X-Personal-Hub-Sync-Protocol", HubProtocol.sync.toString())
            connection.setRequestProperty("X-Personal-Hub-Generation", context.generation)
            if (path.startsWith("/sync/modules/")) connection.setRequestProperty("X-Personal-Hub-Module-Sync-Protocol", HubProtocol.module.toString())
        }
        try {
            if (body != null) {
                connection.doOutput = true
                connection.setRequestProperty("Content-Type", contentType)
                connection.setFixedLengthStreamingMode(body.size)
                connection.outputStream.use { it.write(body) }
            }
            val code = connection.responseCode
            if (code == 401) throw HubException("unauthorized", 401)
            val input = if (code in 200..299) connection.inputStream else connection.errorStream
            val bytes = input?.use { stream ->
                val output = ByteArrayOutputStream()
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val count = stream.read(buffer)
                    if (count < 0) break
                    if (output.size() + count > 40 * 1024 * 1024) throw HubException("response_too_large")
                    output.write(buffer, 0, count)
                }
                output.toByteArray()
            } ?: byteArrayOf()
            if (code !in 200..299) {
                val detail = try { JSONObject(bytes.toString(Charsets.UTF_8)) } catch (_: Exception) { null }
                throw HubException(detail?.optString("error")?.takeIf { it.isNotBlank() } ?: "invalid_response", code, detail)
            }
            return bytes
        } catch (e: IOException) {
            throw HubException("network")
        } finally { connection.disconnect() }
    }
}
