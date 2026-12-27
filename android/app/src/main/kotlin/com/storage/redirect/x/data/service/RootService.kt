package com.storage.redirect.x.data.service

import android.util.Base64
import com.storage.redirect.x.BuildConfig
import com.storage.redirect.x.util.Logger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlin.coroutines.EmptyCoroutineContext

// Root 命令执行结果
data class CommandResult(
    val exitCode: Int,
    val stdout: String,
    val stderr: String
) {
    val isSuccess: Boolean get() = exitCode == 0
}

// 系统用户信息
data class SystemUser(
    val id: Int,
    val name: String
)

// Root 命令执行服务（直接调用 su，无需 MethodChannel）
// 无状态单例，避免各页面重复创建实例
object RootService {
    @Volatile private var cachedSystemUsers: List<SystemUser>? = null

    suspend fun isRootAvailable(): Boolean {
        val available = runCommand("id", timeoutMillis = 30_000, isCancellable = true).isSuccess
        Logger.debug("Root check: available=$available")
        return available
    }

    // MediaProvider 一重启，正在运行的重定向 app 里的 FUSE 就失效了，得让它们冷启动重建挂载
    suspend fun restartMediaProvider(redirectApps: List<String> = emptyList()): Boolean {
        val runningApps = filterRunningApps(redirectApps.filter { isSafePackageName(it) })

        val mediaStop = listOf(
            "am force-stop com.google.android.providers.media.module 2>/dev/null",
            "am force-stop com.android.providers.media.module 2>/dev/null",
            "am force-stop com.android.providers.media 2>/dev/null",
        ).joinToString(" ; ")

        // 查询会把新的 MediaProvider 唤起来；丢后台跟杀 app 并行
        val warmup = "( content query --uri content://media/external/file " +
            "--projection _id --where '1=0' >/dev/null 2>&1 ) &"

        val appStops = runningApps
            .joinToString(" ; ") { "am force-stop ${shellQuote(it)} 2>/dev/null" }

        val command = buildString {
            append(mediaStop)
            append(" ; ")
            append(warmup)
            if (appStops.isNotEmpty()) {
                append(' ')
                append(appStops)
                append(" ;")
            }
            append(" wait")
        }

        val result = runCommand(command)
        if (!result.isSuccess) {
            Logger.warn("restart MediaProvider failed: exit=${result.exitCode} stderr=${result.stderr}")
        } else {
            Logger.info("restart MediaProvider done, killed apps=${runningApps.size}")
        }
        return result.isSuccess
    }

    suspend fun forceStopPackages(packages: Collection<String>): Boolean {
        val targets = packages.filter { isSafePackageName(it) }
        if (targets.isEmpty()) return true
        val command = targets.joinToString(" ; ") { "am force-stop ${shellQuote(it)} 2>/dev/null" }
        return runCommand(command).isSuccess
    }

    private suspend fun filterRunningApps(packages: List<String>): List<String> {
        if (packages.isEmpty()) return emptyList()
        val result = runCommand("ps -A -o NAME 2>/dev/null")
        if (!result.isSuccess) return packages  // 查不到就保守地全算上
        val running = result.stdout.lineSequence()
            .map { it.trim().substringBefore(':') }  // 进程名可能带 :子进程，取主包名
            .toHashSet()
        return packages.filter { it in running }
    }

    private fun isSafePackageName(packageName: String): Boolean =
        packageName.isNotEmpty() &&
            packageName != BuildConfig.APPLICATION_ID &&
            packageName.all { it.isLetterOrDigit() || it == '.' || it == '_' }

    private fun shellQuote(value: String): String = "'" + value.replace("'", "'\\''") + "'"

    // expectedFailureCodes 用于调用方已建模的可预期结果，此类退出码不记为 warning
    suspend fun runCommand(
        command: String,
        expectedFailureCodes: Set<Int> = emptySet(),
        timeoutMillis: Long = 120_000,
        isCancellable: Boolean = false,
    ): CommandResult {
        val callerContext = currentCoroutineContext()
        callerContext.ensureActive()
        return withContext(Dispatchers.IO + if (isCancellable) EmptyCoroutineContext else NonCancellable) {
            try {
                val result = withTimeout(timeoutMillis) {
                    val process = Runtime.getRuntime().exec(arrayOf("su", "-c", command))
                    try {
                        process.outputStream.close()
                        coroutineScope {
                            val stdout = async(Dispatchers.IO) {
                                runInterruptible { process.inputStream.bufferedReader().use { it.readText() } }
                            }
                            val stderr = async(Dispatchers.IO) {
                                runInterruptible { process.errorStream.bufferedReader().use { it.readText() } }
                            }
                            try {
                                val exitCode = runInterruptible { process.waitFor() }
                                CommandResult(exitCode, stdout.await(), stderr.await())
                            } finally {
                                if (process.isAlive) process.destroyForcibly()
                                runCatching { process.inputStream.close() }
                                runCatching { process.errorStream.close() }
                            }
                        }
                    } finally {
                        if (process.isAlive) process.destroyForcibly()
                        runCatching { process.outputStream.close() }
                    }
                }
                if (result.exitCode != 0 && result.exitCode !in expectedFailureCodes) {
                    Logger.warn("Command failed [${result.exitCode}]: $command | stderr=${result.stderr}")
                }
                result
            } catch (_: TimeoutCancellationException) {
                callerContext.ensureActive()
                Logger.error("Command timed out after ${timeoutMillis}ms: $command")
                CommandResult(-1, "", "Command timed out after ${timeoutMillis}ms")
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Logger.error("Command error: $command | ${e.message}")
                CommandResult(-1, "", e.message ?: "")
            }
        }
    }

    suspend fun readFile(path: String): String? {
        val result = runCommand("cat '$path' 2>/dev/null", timeoutMillis = 30_000, isCancellable = true)
        if (!result.isSuccess) Logger.warn("Read file failed: $path")
        return if (result.isSuccess) result.stdout else null
    }

    // 写入文件：使用 base64 编码避免 shell 特殊字符问题
    suspend fun writeFile(path: String, content: String): Boolean {
        val encoded = Base64.encodeToString(
            content.toByteArray(Charsets.UTF_8),
            Base64.NO_WRAP
        )
        val result = runCommand("echo '$encoded' | base64 -d > '$path'")
        if (!result.isSuccess) Logger.error("Write file failed: $path")
        return result.isSuccess
    }

    suspend fun getSystemUsers(forceReload: Boolean = false): List<SystemUser> {
        if (!forceReload) cachedSystemUsers?.let { return it }

        val script = "for dir in /data/system/users/*/; do " +
            "id=\${dir%/}; id=\${id##*/}; " +
            "case \"\$id\" in ''|*[!0-9]*) continue;; esac; " +
            "name=\$(getprop \"persist.sys.user.\$id.name\"); " +
            "echo \"\$id|\$name\"; done"
        val result = runCommand(script, timeoutMillis = 30_000, isCancellable = true)
        if (!result.isSuccess || result.stdout.isBlank()) {
            Logger.warn("Get user list failed, fallback to Owner")
            return listOf(SystemUser(0, DEFAULT_USER_NAMES[0] ?: "Owner"))
        }

        val users = result.stdout.lineSequence().mapNotNull { line ->
            val separator = line.indexOf('|')
            if (separator <= 0) return@mapNotNull null
            val userId = line.substring(0, separator).trim().toIntOrNull() ?: return@mapNotNull null
            if (userId < 0) return@mapNotNull null
            val name = line.substring(separator + 1).trim().ifEmpty {
                DEFAULT_USER_NAMES[userId] ?: "User $userId"
            }
            SystemUser(userId, name)
        }.sortedBy { it.id }.toList()

        val resolved = users.ifEmpty { listOf(SystemUser(0, DEFAULT_USER_NAMES[0] ?: "Owner")) }
        cachedSystemUsers = resolved
        return resolved
    }

    // 用户名默认值在 UI 层通过 strings.xml 覆盖显示，此处仅作 fallback
    private val DEFAULT_USER_NAMES = mapOf(
        0 to "Owner",
        10 to "Work Profile",
        11 to "Guest",
        12 to "Accessibility",
    )
}
