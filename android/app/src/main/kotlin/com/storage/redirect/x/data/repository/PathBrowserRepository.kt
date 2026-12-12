package com.storage.redirect.x.data.repository

import android.annotation.SuppressLint
import com.storage.redirect.x.data.model.PathValidationResult
import com.storage.redirect.x.data.model.RedirectConfig
import com.storage.redirect.x.data.service.RootService

// 私有目录读取结果，区分尚未生成与读取失败
internal sealed interface AppPrivateListing {
    data class Listed(val directories: List<String>) : AppPrivateListing
    data object NotCreated : AppPrivateListing
    data object Failed : AppPrivateListing
}

// 私有目录尚未生成时的专用退出码，与命令失败区分
private const val PRIVATE_DIR_NOT_CREATED_EXIT = 3

// 目录浏览数据源，读取当前用户存储目录并转为相对路径
class PathBrowserRepository {

    // 列出相对目录，默认根目录为 /storage/emulated/{userId}
    suspend fun listRelativeDirectories(userId: Int, relativePath: String): List<String>? {
        val normalized = normalizeRelativePath(relativePath) ?: return null
        val baseDir = "/storage/emulated/$userId"
        val currentDir = if (normalized.isEmpty()) baseDir else "$baseDir/$normalized"

        // -A 列出点前缀目录；仅列目录并保留一层名称，避免文件与额外元信息干扰
        val command = "ls -1 -A -p ${quotePath(currentDir)} 2>/dev/null"
        val result = RootService.runCommand(command, timeoutMillis = 30_000, isCancellable = true)
        if (!result.isSuccess) {
            return null
        }

        return result.stdout
            .lineSequence()
            .map { it.trim() }
            .filter { it.endsWith("/") }
            .map { it.removeSuffix("/") }
            .filter { it.isNotEmpty() }
            .mapNotNull { child ->
                val candidate = if (normalized.isEmpty()) child else "$normalized/$child"
                RedirectConfig.normalizeAllowedPath(candidate)
            }
            .sorted()
            .toList()
    }

    // 私有挂载点属于目标用户和包，不能使用调用方的存储目录。
    // 实体目录在 data/media 后端，storage 视图只有目标应用 specialize 后才可见。
    @SuppressLint("SdCardPath")
    internal suspend fun listAppPrivateDirectories(
        userId: Int,
        packageName: String,
        relativePath: String
    ): AppPrivateListing {
        val normalized = normalizeSimpleRelativePath(relativePath) ?: return AppPrivateListing.Failed
        val realBase = "/data/media/$userId/Android/data/$packageName/sdcard"
        val viewBase = "/storage/emulated/$userId/Android/data/$packageName/sdcard"
        val realDir = if (normalized.isEmpty()) realBase else "$realBase/$normalized"
        val viewDir = if (normalized.isEmpty()) viewBase else "$viewBase/$normalized"

        val command = buildString {
            append("if [ -d ").append(quotePath(realDir)).append(" ]; then ls -1 -A -p ")
            append(quotePath(realDir))
            append("; elif [ -d ").append(quotePath(viewDir)).append(" ]; then ls -1 -A -p ")
            append(quotePath(viewDir))
            append("; else exit $PRIVATE_DIR_NOT_CREATED_EXIT; fi")
        }
        val result = RootService.runCommand(
            command, setOf(PRIVATE_DIR_NOT_CREATED_EXIT), timeoutMillis = 30_000, isCancellable = true,
        )
        if (result.exitCode == PRIVATE_DIR_NOT_CREATED_EXIT) return AppPrivateListing.NotCreated
        if (!result.isSuccess) return AppPrivateListing.Failed

        val directories = result.stdout
            .lineSequence()
            .map { it.trim() }
            .filter { it.endsWith("/") }
            .map { it.removeSuffix("/") }
            .filter { it.isNotEmpty() }
            .map { child ->
                if (normalized.isEmpty()) child else "$normalized/$child"
            }
            .sorted()
            .toList()
        return AppPrivateListing.Listed(directories)
    }

    private fun normalizeRelativePath(raw: String): String? {
        if (raw.isBlank()) return ""
        val validated = RedirectConfig.validateAllowedPath(raw)
        return when (validated) {
            is PathValidationResult.Valid -> validated.normalized
            else -> null
        }
    }

    private fun quotePath(path: String): String = "'" + path.replace("'", "'\\''") + "'"

    // 私有路径仅拒绝独立的遍历段，不误拒绝名称中的连续点。
    private fun normalizeSimpleRelativePath(raw: String): String? {
        if (raw.isBlank()) return ""
        val trimmed = raw.trim().trimEnd('/')
        if (trimmed.startsWith("/") || trimmed.split('/').any { it == "." || it == ".." }) return null
        return trimmed
    }
}
