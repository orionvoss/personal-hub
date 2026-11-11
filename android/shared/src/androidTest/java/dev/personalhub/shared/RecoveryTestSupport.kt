package dev.personalhub.shared

import android.content.Context
import android.content.ContextWrapper
import android.database.DatabaseErrorHandler
import android.database.sqlite.SQLiteDatabase
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.ServerSocket
import java.net.Socket
import java.net.URL
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference
import org.json.JSONObject

/** Each instance owns a new test directory. Existing application databases are never opened. */
internal class IsolatedHubContext(base: Context, val root: File) : ContextWrapper(base) {
    init { check(root.mkdirs() || root.isDirectory) }
    override fun getApplicationContext(): Context = this
    override fun getDatabasePath(name: String): File {
        val requested = File(name)
        val target = if (requested.isAbsolute) requested else File(root, name)
        check(target.canonicalPath.startsWith(root.canonicalPath + File.separator)) { "Test database must remain in its new isolated directory" }
        return target
    }
    override fun getFilesDir(): File = File(root, "files").also { it.mkdirs() }
    override fun getNoBackupFilesDir(): File = File(root, "no-backup").also { it.mkdirs() }
    override fun openOrCreateDatabase(name: String, mode: Int, factory: SQLiteDatabase.CursorFactory?): SQLiteDatabase =
        SQLiteDatabase.openOrCreateDatabase(getDatabasePath(name), factory)
    override fun openOrCreateDatabase(name: String, mode: Int, factory: SQLiteDatabase.CursorFactory?, errorHandler: DatabaseErrorHandler?): SQLiteDatabase =
        SQLiteDatabase.openOrCreateDatabase(getDatabasePath(name).path, factory, errorHandler)
}

internal data class WireTrace(val method: String, val path: String, val body: String, val status: Int,
                              val sequence: Long?, val nextCursor: Long?, val hasMore: Boolean?)

/** A bounded, test-only HTTP proxy forwards to the real Rust fixture and cuts selected replies. */
internal class RecoveryProxy(private val upstream: String, listenPort: Int = 0) : AutoCloseable {
    enum class Fault { BEFORE_FORWARD, TRUNCATE_SUCCESS, EMPTY_SUCCESS, RECOVERY_GATE, LEGACY_SYNC, LEGACY_MODULE }
    private data class Armed(val path: String, val fault: Fault, val error: String? = null)
    private val server = ServerSocket().apply {
        reuseAddress = true
        bind(InetSocketAddress(InetAddress.getByName("127.0.0.1"), listenPort), 16)
    }
    private val workers = Executors.newCachedThreadPool { task -> Thread(task, "hub-recovery-fixture").apply { isDaemon = true } }
    private val armed = AtomicReference<Armed?>(null)
    val traces = CopyOnWriteArrayList<WireTrace>()
    val origin: String = "http://127.0.0.1:${server.localPort}"
    @Volatile private var running = true

    init {
        require(upstream.startsWith("http://127.0.0.1:")) { "Only the ADB-reversed isolated loopback server is allowed" }
        workers.submit {
            while (running) {
                try { val client = server.accept(); workers.submit { serve(client) } }
                catch (e: Exception) { if (running) throw e }
            }
        }
    }
    fun arm(path: String, fault: Fault) { check(armed.compareAndSet(null, Armed(path, fault))) }
    fun gate(path: String, error: String) { check(armed.compareAndSet(null, Armed(path, Fault.RECOVERY_GATE, error))) }
    fun count(path: String): Int = traces.count { it.path.substringBefore('?') == path }

    private fun line(input: BufferedInputStream): String {
        val bytes = ByteArrayOutputStream()
        while (true) {
            val next = input.read(); if (next < 0) throw java.io.EOFException()
            if (next == 10) break
            check(bytes.size() < 16384); if (next != 13) bytes.write(next)
        }
        return bytes.toString("ISO-8859-1")
    }
    private fun serve(socket: Socket) = socket.use { client ->
        try {
            client.soTimeout = 60000
            val input = BufferedInputStream(client.getInputStream())
            val request = line(input).split(' '); check(request.size == 3)
            val method = request[0]; val path = request[1]
            check(path.startsWith('/') && !path.startsWith("//"))
            val headers = linkedMapOf<String, String>()
            while (true) { val line = line(input); if (line.isEmpty()) break; val colon = line.indexOf(':'); check(colon > 0); headers[line.substring(0, colon).lowercase()] = line.substring(colon + 1).trim() }
            val length = headers["content-length"]?.toInt() ?: 0; check(length in 0..(256 * 1024))
            val body = ByteArray(length); var read = 0
            while (read < length) { val n = input.read(body, read, length - read); if (n < 0) throw java.io.EOFException(); read += n }
            val candidate = armed.get()
            val fault = if (candidate != null && candidate.path == path.substringBefore('?') && armed.compareAndSet(candidate, null)) candidate.fault else null
            val visibleBody = if (path.startsWith("/auth/")) "[authentication body omitted]" else body.toString(Charsets.UTF_8)
            if (fault == Fault.RECOVERY_GATE) {
                val response = JSONObject().put("error", candidate!!.error).toString().toByteArray(Charsets.UTF_8)
                traces += WireTrace(method, path, visibleBody, 409, null, null, null)
                client.getOutputStream().apply {
                    write("HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: ${response.size}\r\nConnection: close\r\n\r\n".toByteArray())
                    write(response); flush()
                }
                return@use
            }
            if (fault == Fault.BEFORE_FORWARD) {
                traces += WireTrace(method, path, visibleBody, 0, null, null, null)
                // Return a syntactically truncated response so HttpURLConnection cannot transparently retry a POST.
                client.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{".toByteArray())
                return@use
            }
            val connection = URL(upstream + path).openConnection(Proxy.NO_PROXY) as HttpURLConnection
            try {
                connection.requestMethod = method; connection.instanceFollowRedirects = false
                connection.connectTimeout = 12000; connection.readTimeout = 45000
                for ((name, value) in headers) if (name !in setOf("host", "origin", "content-length", "connection", "accept-encoding")) connection.setRequestProperty(name, value)
                connection.setRequestProperty("Origin", upstream)
                connection.setRequestProperty("Accept-Encoding", "identity")
                if (length > 0) { connection.doOutput = true; connection.setFixedLengthStreamingMode(length); connection.outputStream.use { it.write(body) } }
                val status = connection.responseCode
                val response = (if (status in 200..299) connection.inputStream else connection.errorStream)?.use { it.readBytes() } ?: byteArrayOf()
                val json = try { JSONObject(response.toString(Charsets.UTF_8)) } catch (_: Exception) { null }
                traces += WireTrace(method, path, visibleBody, status,
                    if (json != null && json.has("sequence")) json.optLong("sequence") else null,
                    if (json != null && json.has("next_cursor")) json.optLong("next_cursor") else null,
                    if (json != null && json.has("has_more")) json.optBoolean("has_more") else null)
                val outgoing = when {
                    status !in 200..299 -> response
                    fault == Fault.EMPTY_SUCCESS -> "{}".toByteArray()
                    fault == Fault.LEGACY_SYNC -> checkNotNull(json).put("sync_protocol", 14).toString().toByteArray()
                    fault == Fault.LEGACY_MODULE -> checkNotNull(json).put("module_sync_protocol", 1).toString().toByteArray()
                    else -> response
                }
                val header = "HTTP/1.1 $status Result\r\nContent-Type: application/json\r\nContent-Length: ${outgoing.size}\r\nConnection: close\r\n\r\n"
                client.getOutputStream().apply {
                    write(header.toByteArray(Charsets.ISO_8859_1))
                    if (fault == Fault.TRUNCATE_SUCCESS && status in 200..299) write(outgoing, 0, 1) else write(outgoing)
                    flush()
                }
            } finally { connection.disconnect() }
        } catch (_: Exception) {
            // The caller observes the closed connection. No credentials or response bodies are logged.
        }
    }
    override fun close() { running = false; server.close(); workers.shutdownNow() }
}
