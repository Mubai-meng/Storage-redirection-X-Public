package com.storage.redirect.x.data.repository

import android.content.ContentResolver
import android.net.Uri
import android.util.Base64
import com.google.gson.GsonBuilder
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.storage.redirect.x.data.model.AppRedirectConfig
import com.storage.redirect.x.data.service.RootService
import com.storage.redirect.x.util.Logger
import com.storage.redirect.x.util.Paths
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import java.util.zip.ZipInputStream
import kotlin.coroutines.CoroutineContext

private const val MAX_BACKUP_BYTES = 16L * 1024 * 1024
private const val MAX_ZIP_EXPANDED_BYTES = 64L * 1024 * 1024
private const val MAX_ZIP_ENTRIES = 4096

data class BackupExportResult(
    val isSuccess: Boolean,
    val packageCount: Int,
)

data class RestoreResult(
    val isSuccess: Boolean,
    val restoredPackageCount: Int,
)

// 备份与还原仓库：负责包名配置的导出与恢复。
class BackupRestoreRepository {

    private val gson = GsonBuilder().setPrettyPrinting().create()
    private val packageNameRegex = Regex("^[A-Za-z0-9_.]+$")
    private val templateRepo = TemplateRepository()

    // 备份所有包名配置到统一文件。
    suspend fun backupPackageConfigs(): BackupExportResult = withContext(Dispatchers.IO) {
        if (!RootService.isRootAvailable()) {
            Logger.warn("Backup package configs failed: root unavailable")
            return@withContext BackupExportResult(isSuccess = false, packageCount = 0)
        }

        if (!RootService.runCommand("mkdir -p ${Paths.BACKUP_DIR}").isSuccess) {
            Logger.error("Backup package configs failed: cannot create backup directory")
            return@withContext BackupExportResult(isSuccess = false, packageCount = 0)
        }

        val backupJson = JsonObject().apply {
            addProperty("version", 1)
            addProperty("created_at", System.currentTimeMillis())
        }
        val packagesObj = JsonObject()

        val listResult = RootService.runCommand(
            "ls ${Paths.APPS_CONFIG_DIR}/*.json 2>/dev/null",
            timeoutMillis = 30_000L,
            isCancellable = true,
        )
        if (listResult.isSuccess) {
            val configPaths = listResult.stdout.trim().lines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && it.endsWith(".json") }

            for (configPath in configPaths) {
                currentCoroutineContext().ensureActive()
                val fileName = configPath.substringAfterLast('/')
                val packageName = fileName.removeSuffix(".json")
                if (!packageNameRegex.matches(packageName)) {
                    Logger.warn("Skip invalid package config: $packageName")
                    continue
                }

                val content = RootService.readFile(configPath)
                if (content.isNullOrBlank()) {
                    Logger.warn("Skip empty config file: $configPath")
                    continue
                }

                val encoded = Base64.encodeToString(content.toByteArray(Charsets.UTF_8), Base64.NO_WRAP)
                packagesObj.addProperty(packageName, encoded)
            }
        }

        backupJson.add("packages", packagesObj)
        backupJson.add("templates", templateRepo.templatesToBackupJson())
        val backupContent = gson.toJson(backupJson) + "\n"
        val packageCount = packagesObj.entrySet().size
        val isSuccess = RootService.writeFile(Paths.APPS_CONFIG_BACKUP_FILE, backupContent)
        if (isSuccess) {
            Logger.info("Backup package configs succeeded: ${Paths.APPS_CONFIG_BACKUP_FILE}, packageCount=$packageCount")
        } else {
            Logger.error("Backup package configs failed: write backup file failed")
        }
        return@withContext BackupExportResult(isSuccess = isSuccess, packageCount = packageCount)
    }

    // 导出包名配置备份到 SAF 选中的 ZIP 文件。
    suspend fun exportPackageConfigsZip(contentResolver: ContentResolver, outputUri: Uri): BackupExportResult = withContext(Dispatchers.IO) {
        if (!RootService.isRootAvailable()) {
            Logger.warn("Export package configs failed: root unavailable")
            return@withContext BackupExportResult(isSuccess = false, packageCount = 0)
        }

        val backupResult = backupPackageConfigs()
        if (!backupResult.isSuccess) {
            Logger.error("Export package configs failed: local backup generation failed")
            return@withContext backupResult
        }

        val backupContent = RootService.readFile(Paths.APPS_CONFIG_BACKUP_FILE)
        if (backupContent.isNullOrBlank()) {
            Logger.error("Export package configs failed: local backup content is empty")
            return@withContext BackupExportResult(isSuccess = false, packageCount = backupResult.packageCount)
        }

        val zipSuccess = try {
            val outputStream = contentResolver.openOutputStream(outputUri, "w")
            if (outputStream == null) {
                Logger.error("Export package configs failed: cannot open output stream")
                return@withContext BackupExportResult(isSuccess = false, packageCount = backupResult.packageCount)
            }
            outputStream.use { stream ->
                ZipOutputStream(BufferedOutputStream(stream)).use { zip ->
                    val entry = ZipEntry(Paths.APPS_CONFIG_BACKUP_FILE.substringAfterLast('/'))
                    zip.putNextEntry(entry)
                    zip.write(backupContent.toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                }
            }
            Logger.info("Export package configs ZIP succeeded: $outputUri")
            true
        } catch (error: CancellationException) {
            throw error
        } catch (e: Exception) {
            Logger.error("Export package configs ZIP failed", e)
            false
        }

        return@withContext BackupExportResult(isSuccess = zipSuccess, packageCount = backupResult.packageCount)
    }

    // 从本地备份文件恢复包名配置。
    suspend fun restorePackageConfigs(): RestoreResult = withContext(Dispatchers.IO) {
        if (!RootService.isRootAvailable()) {
            Logger.warn("Restore package configs failed: root unavailable")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }

        val backupContent = RootService.readFile(Paths.APPS_CONFIG_BACKUP_FILE)
        if (backupContent.isNullOrBlank()) {
            Logger.error("Restore package configs failed: backup file missing or empty")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }

        restorePackageConfigsFromContent(backupContent, Paths.APPS_CONFIG_BACKUP_FILE)
    }

    // 从 SAF 选中的备份文件恢复包名配置。
    suspend fun restorePackageConfigsFromUri(contentResolver: ContentResolver, inputUri: Uri): RestoreResult = withContext(Dispatchers.IO) {
        if (!RootService.isRootAvailable()) {
            Logger.warn("Restore package configs failed: root unavailable")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }

        val backupContent = loadBackupContentFromUri(contentResolver, inputUri)
        if (backupContent.isNullOrBlank()) {
            Logger.error("Restore package configs failed: selected file is empty or unsupported: $inputUri")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }

        val normalizedContent = ensureTrailingNewline(backupContent)
        val restoreResult = restorePackageConfigsFromContent(normalizedContent, inputUri.toString())
        if (!restoreResult.isSuccess) {
            return@withContext restoreResult
        }

        val prepareBackupDirResult = RootService.runCommand("mkdir -p ${Paths.BACKUP_DIR}")
        if (!prepareBackupDirResult.isSuccess) {
            Logger.warn("Restore package configs: cannot create backup directory, skip local backup cache refresh")
        } else if (!RootService.writeFile(Paths.APPS_CONFIG_BACKUP_FILE, normalizedContent)) {
            Logger.warn("Restore package configs: cannot refresh local backup cache")
        }

        restoreResult
    }

    private suspend fun loadBackupContentFromUri(contentResolver: ContentResolver, inputUri: Uri): String? =
        withContext(Dispatchers.IO) {
            try {
                val inputStream = contentResolver.openInputStream(inputUri)
                if (inputStream == null) {
                    Logger.error("Restore package configs failed: cannot open input stream: $inputUri")
                    return@withContext null
                }
                inputStream.use { stream ->
                    val input = BoundedInputStream(stream, MAX_BACKUP_BYTES, currentCoroutineContext()).buffered()
                    input.mark(4)
                    val isZip = input.read() == 'P'.code && input.read() == 'K'.code
                    input.reset()
                    if (isZip) extractBackupJsonFromZip(input) else readBackupEntry(input, true)
                }
            } catch (error: CancellationException) {
                throw error
            } catch (e: Exception) {
                Logger.error("Restore package configs failed: read selected file error", e)
                null
            }
        }

    private suspend fun extractBackupJsonFromZip(input: InputStream): String? {
        val targetName = Paths.APPS_CONFIG_BACKUP_FILE.substringAfterLast('/')
        ZipInputStream(input).use { zip ->
            val expanded = BoundedInputStream(zip, MAX_ZIP_EXPANDED_BYTES, currentCoroutineContext())
            var fallbackJson: String? = null
            var entryCount = 0
            var entry = zip.nextEntry
            while (entry != null) {
                if (++entryCount > MAX_ZIP_ENTRIES) throw IOException("ZIP entry count exceeds $MAX_ZIP_ENTRIES")
                val entryName = entry.name.substringAfterLast('/')
                val isTarget = !entry.isDirectory && entryName == targetName
                val isFallback = !entry.isDirectory && fallbackJson == null && entryName.endsWith(".json")
                // 非候选条目只流式丢弃，仍计入总解压预算，避免 closeEntry 隐式解压绕过限额。
                val content = readBackupEntry(expanded, isTarget || isFallback)
                if (content != null) {
                    if (isTarget) return content
                    if (isFallback) fallbackJson = content
                }
                zip.closeEntry()
                entry = zip.nextEntry
            }
            return fallbackJson
        }
    }

    private fun readBackupEntry(input: InputStream, shouldCapture: Boolean): String? {
        val output = if (shouldCapture) ByteArrayOutputStream() else null
        val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
        while (true) {
            val count = input.read(buffer)
            if (count < 0) break
            if (output != null) {
                if (output.size().toLong() + count > MAX_BACKUP_BYTES) {
                    throw IOException("Backup JSON exceeds $MAX_BACKUP_BYTES bytes")
                }
                output.write(buffer, 0, count)
            }
        }
        return output?.toString(Charsets.UTF_8.name())?.takeIf { it.isNotBlank() }
    }

    private class BoundedInputStream(
        private val input: InputStream,
        private val maxBytes: Long,
        private val coroutineContext: CoroutineContext,
    ) : InputStream() {
        private var bytesRead = 0L

        override fun read(): Int {
            coroutineContext.ensureActive()
            val value = input.read()
            if (value >= 0) recordRead(1)
            return value
        }

        override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
            coroutineContext.ensureActive()
            val count = input.read(buffer, offset, length)
            if (count > 0) recordRead(count)
            return count
        }

        private fun recordRead(count: Int) {
            bytesRead += count
            if (bytesRead > maxBytes) throw IOException("Backup stream exceeds $maxBytes bytes")
        }

        override fun close() = input.close()
    }

    private fun ensureTrailingNewline(content: String): String {
        return if (content.endsWith("\n")) content else "$content\n"
    }

    private fun isValidPackageConfigContent(packageName: String, content: String): Boolean {
        return try {
            val json = JsonParser.parseString(content).asJsonObject
            val users = json.getAsJsonObject("users") ?: return false
            users.entrySet().isNotEmpty() && users.entrySet().all { (_, userElement) ->
                if (!userElement.isJsonObject) false
                else {
                    AppRedirectConfig.fromUserJson(packageName, userElement.asJsonObject)
                    true
                }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            false
        }
    }

    private suspend fun restorePackageConfigsFromContent(backupContent: String, source: String): RestoreResult = withContext(Dispatchers.IO) {
        val backupJson = try {
            JsonParser.parseString(backupContent).asJsonObject
        } catch (error: CancellationException) {
            throw error
        } catch (e: Exception) {
            Logger.error("Restore package configs failed: invalid backup file format", e)
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }
        if (!backupJson.has("packages") || !backupJson.get("packages").isJsonObject) {
            Logger.warn("Restore package configs failed: missing packages object")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }
        val packagesObj = backupJson.getAsJsonObject("packages")

        data class RestorePayload(
            val content: String,
        )

        val payloads = linkedMapOf<String, RestorePayload>()

        for ((packageName, encodedElement) in packagesObj.entrySet()) {
            currentCoroutineContext().ensureActive()
            if (!packageNameRegex.matches(packageName)) {
                Logger.warn("Restore package configs failed: invalid package name $packageName")
                return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
            }
            if (!encodedElement.isJsonPrimitive || !encodedElement.asJsonPrimitive.isString) {
                Logger.warn("Restore package configs failed: invalid package data format $packageName")
                return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
            }

            val decoded = try {
                val bytes = Base64.decode(encodedElement.asString, Base64.DEFAULT)
                bytes.toString(Charsets.UTF_8)
            } catch (error: CancellationException) {
                throw error
            } catch (e: Exception) {
                Logger.error("Restore package configs failed: Base64 decode failed $packageName", e)
                return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
            }
            if (!isValidPackageConfigContent(packageName, decoded)) {
                Logger.warn("Restore package configs failed: invalid package config content $packageName")
                return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
            }

            val normalizedContent = if (decoded.endsWith("\n")) decoded else "$decoded\n"
            payloads[packageName] = RestorePayload(
                content = normalizedContent,
            )
        }

        val tempDir = "${Paths.CONFIG_DIR}/apps.restore_tmp"
        val prepareResult = RootService.runCommand("rm -rf $tempDir && mkdir -p $tempDir")
        if (!prepareResult.isSuccess) {
            Logger.error("Restore package configs failed: cannot prepare temp directory")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }

        var restoredPackageCount = 0
        for ((packageName, payload) in payloads) {
            if (!RootService.writeFile("$tempDir/$packageName.json", payload.content)) {
                RootService.runCommand("rm -rf $tempDir")
                Logger.error("Restore package configs failed: write temp failed $packageName")
                return@withContext RestoreResult(isSuccess = false, restoredPackageCount = restoredPackageCount)
            }
            restoredPackageCount++
        }

        val replaceResult = RootService.runCommand("mkdir -p ${Paths.CONFIG_DIR} && rm -rf ${Paths.APPS_CONFIG_DIR} && mv $tempDir ${Paths.APPS_CONFIG_DIR}")
        if (!replaceResult.isSuccess) {
            RootService.runCommand("rm -rf $tempDir")
            Logger.error("Restore package configs failed: cannot replace config directory")
            return@withContext RestoreResult(isSuccess = false, restoredPackageCount = 0)
        }

        templateRepo.restoreTemplatesFromBackup(backupJson)

        Logger.info("Restore package configs succeeded: source=${source}, restored=${restoredPackageCount}")
        return@withContext RestoreResult(isSuccess = true, restoredPackageCount = restoredPackageCount)
    }
}
