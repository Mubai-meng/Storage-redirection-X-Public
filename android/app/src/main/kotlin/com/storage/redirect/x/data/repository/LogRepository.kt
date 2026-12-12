package com.storage.redirect.x.data.repository

import com.storage.redirect.x.data.service.RootService
import com.storage.redirect.x.util.Paths

class LogRepository {

    private var lastFileSignature: String? = null

    suspend fun load(lineCount: Int): String? {
        if (!RootService.isRootAvailable()) return null
        val result = RootService.runCommand(
            logCommand("running-tail ${lineCount.coerceIn(1, 500)}"),
            timeoutMillis = 30_000L,
            isCancellable = true,
        )
        return if (result.isSuccess) result.stdout else null
    }

    suspend fun export(): String? {
        if (!RootService.isRootAvailable()) return null
        val result = RootService.runCommand(
            logCommand("running-export"),
            timeoutMillis = 30_000L,
            isCancellable = true,
        )
        return if (result.isSuccess) result.stdout else null
    }

    suspend fun clear(): Boolean {
        if (!RootService.isRootAvailable()) return false
        val result = RootService.runCommand(logCommand("control clear-running"))
        if (result.isSuccess) lastFileSignature = null
        return result.isSuccess
    }

    suspend fun hasLogFileChanged(): Boolean {
        val files = Paths.runningLogFiles.joinToString(" ") { "'${it}'" }
        val result = RootService.runCommand(
            "for file in $files; do " +
                "if [ -e \"\$file\" ]; then " +
                "stat -c '%n:%i:%s:%y' \"\$file\" || exit \$?; fi; done",
            timeoutMillis = 30_000L,
            isCancellable = true,
        )
        if (!result.isSuccess) return false
        val signature = result.stdout
        if (signature == lastFileSignature) return false
        lastFileSignature = signature
        return true
    }

    private fun logCommand(arguments: String): String =
        "for binary in ${Paths.MODULE_DIR}/bin/*/srx_logd; do " +
            "[ -x \"\$binary\" ] || continue; " +
            "\"\$binary\" $arguments; exit \$?; done; exit 1"
}
