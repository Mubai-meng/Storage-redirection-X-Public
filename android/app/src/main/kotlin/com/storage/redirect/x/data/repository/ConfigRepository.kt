package com.storage.redirect.x.data.repository

import com.google.gson.GsonBuilder
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.storage.redirect.x.data.model.AppRedirectConfig
import com.storage.redirect.x.data.model.RedirectConfig
import com.storage.redirect.x.data.service.MonitorService
import com.storage.redirect.x.data.service.RootService
import com.storage.redirect.x.util.Logger
import com.storage.redirect.x.util.Paths
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val FILE_DUMP_MARKER = "@@SRX@@"

// 配置仓库：读取/写入全局配置和应用配置
class ConfigRepository {

    private val gson = GsonBuilder().setPrettyPrinting().create()

    // 加载完整配置
    suspend fun load(userId: Int): RedirectConfig = withContext(Dispatchers.IO) {
        Logger.debug("Load config: userId=$userId")
        val globalConfig = readGlobalConfig()
        val appConfigs = readAllAppConfigs(userId)
        val redirectApps = appConfigs.filter { it.isEnabled }.map { it.packageName }

        Logger.debug("Load config done: redirected=${redirectApps.size}, total=${appConfigs.size}")
        RedirectConfig(
            userId = userId,
            isFileMonitorEnabled = globalConfig.isFileMonitorEnabled,
            isFuseFixerEnabled = globalConfig.isFuseFixerEnabled,
            redirectApps = redirectApps,
            appConfigs = appConfigs,
        )
    }

    suspend fun loadPackages(userId: Int, packageNames: Collection<String>): RedirectConfig = withContext(Dispatchers.IO) {
        val targetPackages = packageNames.asSequence()
            .map { it.trim() }
            .filter { it.isNotEmpty() }
            .toSortedSet()
        Logger.debug("Load partial config: userId=$userId, appCount=${targetPackages.size}")
        val globalConfig = readGlobalConfig()
        val appConfigs = targetPackages.mapNotNull { readAppConfig(it, userId) }
        val redirectApps = appConfigs.filter { it.isEnabled }.map { it.packageName }
        RedirectConfig(
            userId = userId,
            isFileMonitorEnabled = globalConfig.isFileMonitorEnabled,
            isFuseFixerEnabled = globalConfig.isFuseFixerEnabled,
            redirectApps = redirectApps,
            appConfigs = appConfigs,
        )
    }

    // 保存完整配置
    suspend fun save(config: RedirectConfig): Boolean = withContext(Dispatchers.IO) {
        Logger.debug("Save config: userId=${config.userId}, appCount=${config.appConfigs.size}")
        if (!writeGlobalConfig(config.isFileMonitorEnabled, config.isFuseFixerEnabled)) {
            Logger.error("Save global config failed")
            return@withContext false
        }
        if (!ensureAppsConfigDir()) {
            Logger.error("Prepare app config directory failed")
            return@withContext false
        }

        for (appConfig in config.appConfigs) {
            if (!writeAppConfigFile(appConfig, config.userId)) {
                Logger.error("Save app config failed: ${appConfig.packageName}")
                return@withContext false
            }
        }
        Logger.debug("Config saved")
        true
    }

    // 仅保存受影响的应用配置，避免小改动触发整份配置重写
    suspend fun saveAppConfigs(config: RedirectConfig, packageNames: Collection<String>): Boolean =
        withContext(Dispatchers.IO) {
            val targetPackages = packageNames.asSequence()
                .map { it.trim() }
                .filter { it.isNotEmpty() }
                .toSortedSet()
            Logger.debug("Save partial app configs: userId=${config.userId}, appCount=${targetPackages.size}")
            if (targetPackages.isEmpty()) {
                return@withContext true
            }
            if (!ensureAppsConfigDir()) {
                Logger.error("Prepare app config directory failed")
                return@withContext false
            }

            currentCoroutineContext().ensureActive()
            // 共享 UID 组的一次修改必须整批落盘，页面退出取消协程时不能只写前几个包。
            val isSaved = appWriteMutex.withLock {
                withContext(NonCancellable) batch@{
                    for (packageName in targetPackages) {
                        val appConfig = config.getAppConfig(packageName)
                        if (appConfig == null) {
                            Logger.debug("App config missing, skip saving: $packageName")
                            continue
                        }
                        if (!writeAppConfigFileLocked(appConfig, config.userId)) {
                            Logger.error("Save app config failed: $packageName")
                            return@batch false
                        }
                    }
                    Logger.debug("Partial app configs saved")
                    RootService.forceStopPackages(targetPackages)
                    true
                }
            }
            currentCoroutineContext().ensureActive()
            isSaved
        }

    suspend fun setFuseFixerEnabled(
        isEnabled: Boolean,
        onPersisted: (suspend () -> Unit)? = null,
    ): Boolean =
        withContext(Dispatchers.IO) {
            writeGlobalConfig(isFuseFixerEnabled = isEnabled, onPersisted = onPersisted)
        }

    suspend fun readFuseFixerEnabled(): Boolean = readGlobalConfig().isFuseFixerEnabled

    // 保留其他用户；最后一个用户删除后，将文件移入备份目录。
    suspend fun deleteAppConfigs(userId: Int, packageNames: Collection<String>, backupDir: String): Boolean =
        withContext(Dispatchers.IO) {
            for (packageName in packageNames.toSortedSet()) {
                if (!deleteAppConfig(userId, packageName, backupDir)) return@withContext false
            }
            RootService.forceStopPackages(packageNames)
            true
        }

    private suspend fun deleteAppConfig(userId: Int, packageName: String, backupDir: String): Boolean {
        val isDeleted = appWriteMutex.withLock {
            currentCoroutineContext().ensureActive()
            withContext(NonCancellable + Dispatchers.IO) {
                val content = RootService.readFile(Paths.appConfigFile(packageName)) ?: return@withContext false
                val json = try {
                    JsonParser.parseString(content).asJsonObject
                } catch (e: Exception) {
                    Logger.error("Parse app config failed: $packageName", e)
                    return@withContext false
                }
                val users = json.getAsJsonObject("users") ?: return@withContext false
                if (users.remove(userId.toString()) == null) return@withContext true
                if (users.size() == 0) archiveAppConfigFiles(packageName, backupDir)
                else writeAppConfigJson(packageName, json)
            }
        }
        currentCoroutineContext().ensureActive()
        return isDeleted
    }

    private suspend fun archiveAppConfigFiles(packageName: String, backupDir: String): Boolean {
        val path = Paths.appConfigFile(packageName)
        if (!RootService.runCommand("mv '$path' '$backupDir/$packageName.removed.json'").isSuccess) return false
        val sharedPath = Paths.sharedAppConfigFile(packageName)
        return RootService.runCommand(
            "if [ -e '$sharedPath' ]; then mv '$sharedPath' '$backupDir/$packageName.shared.removed.json'; fi"
        ).isSuccess
    }

    suspend fun readFileMonitorEnabled(): Boolean = readGlobalConfig().isFileMonitorEnabled.also {
        publishMonitorEnabled(it)
    }

    suspend fun setFileMonitorEnabled(isEnabled: Boolean): Boolean = withContext(Dispatchers.IO) {
        writeGlobalConfig(isFileMonitorEnabled = isEnabled)
    }

    suspend fun readFileMonitorRetention(): Long = readGlobalConfig().fileMonitorRetentionSeconds

    suspend fun setFileMonitorRetention(seconds: Long): Boolean =
        withContext(Dispatchers.IO) {
            if (seconds !in MONITOR_RETENTION_OPTIONS) return@withContext false
            writeGlobalConfig(retentionSeconds = seconds)
        }

    // 读取全局配置，字段缺失时走保守默认
    private suspend fun readGlobalConfig(): GlobalConfig = withContext(Dispatchers.IO) {
        val content = RootService.readFile(Paths.GLOBAL_CONFIG_FILE)
        if (content.isNullOrBlank()) return@withContext GlobalConfig()
        try {
            val json = JsonParser.parseString(content).asJsonObject
            GlobalConfig(
                isFileMonitorEnabled = json.get("file_monitor_enabled")?.asBoolean ?: true,
                isFuseFixerEnabled = json.get("fuse_fixer_enabled")?.asBoolean ?: false,
                fileMonitorRetentionSeconds =
                    json.get("file_monitor_retention_seconds")?.asLong?.takeIf { it >= 0 }
                        ?: 604800L,
            )
        } catch (_: Exception) {
            GlobalConfig()
        }
    }

    private suspend fun readAllAppConfigs(userId: Int): List<AppRedirectConfig> {
        // 一次 awk 遍历全部配置，空目录不触发读取错误
        val result = RootService.runCommand(
            "set -- ${Paths.APPS_CONFIG_DIR}/*.json; [ -f \"\$1\" ] || exit 0; " +
                "awk 'FNR==1{print \"$FILE_DUMP_MARKER\" FILENAME}{print}' \"\$@\"",
            timeoutMillis = 30_000L,
            isCancellable = true,
        )
        if (!result.isSuccess || result.stdout.isBlank()) return emptyList()
        return parseAppConfigDump(result.stdout, userId)
    }

    // 解析 awk 输出：@@SRX@@<路径> 行作条目分隔，其余为 json 原文
    private suspend fun parseAppConfigDump(stdout: String, userId: Int): List<AppRedirectConfig> {
        val appConfigs = ArrayList<AppRedirectConfig>()
        val content = StringBuilder()
        var packageName: String? = null
        fun flush() {
            val name = packageName ?: return
            parseAppConfigContent(name, content.toString(), userId)?.let { appConfigs.add(it) }
            content.clear()
        }
        val coroutineContext = currentCoroutineContext()
        for (line in stdout.lineSequence()) {
            coroutineContext.ensureActive()
            if (line.startsWith(FILE_DUMP_MARKER)) {
                flush()
                val fileName = line.removePrefix(FILE_DUMP_MARKER).substringAfterLast('/')
                packageName = fileName.removeSuffix(".json")
            } else {
                content.appendLine(line)
            }
        }
        flush()
        return appConfigs.sortedBy { it.packageName }
    }

    // 读取单个应用配置
    private suspend fun readAppConfig(packageName: String, userId: Int): AppRedirectConfig? {
        val path = Paths.appConfigFile(packageName)
        val content = RootService.readFile(path) ?: return null
        return parseAppConfigContent(packageName, content, userId)
    }

    private fun parseAppConfigContent(packageName: String, content: String, userId: Int): AppRedirectConfig? {
        if (content.isBlank()) return null
        return try {
            val json = JsonParser.parseString(content).asJsonObject
            val users = json.getAsJsonObject("users") ?: return null
            val userObj = users.getAsJsonObject(userId.toString()) ?: return null
            AppRedirectConfig.fromUserJson(packageName, userObj)
        } catch (e: Exception) {
            Logger.error("Parse app config failed: $packageName", e)
            null
        }
    }

    // 写入全局配置
    private suspend fun writeGlobalConfig(
        isFileMonitorEnabled: Boolean? = null,
        isFuseFixerEnabled: Boolean? = null,
        retentionSeconds: Long? = null,
        onPersisted: (suspend () -> Unit)? = null,
    ): Boolean {
        val isSaved = globalWriteMutex.withLock {
            currentCoroutineContext().ensureActive()
            // 已开始的落盘、共享镜像与策略更新必须作为一组完成。
            withContext(NonCancellable + Dispatchers.IO) {
                if (!ensureConfigDir()) {
                    return@withContext false
                }
                val existing = RootService.readFile(Paths.GLOBAL_CONFIG_FILE)
                val globalJson = try {
                    updateGlobalConfig(
                        existing,
                        isFileMonitorEnabled,
                        isFuseFixerEnabled,
                        retentionSeconds,
                    )
                } catch (error: RuntimeException) {
                    Logger.error("Parse global config failed", error)
                    return@withContext false
                }
                val content = gson.toJson(globalJson) + "\n"
                val temporary = "${Paths.GLOBAL_CONFIG_FILE}.tmp"
                val isWritten =
                    RootService.writeFile(temporary, content) &&
                        RootService.runCommand(
                                "chmod 644 '$temporary' && mv -f '$temporary' '${Paths.GLOBAL_CONFIG_FILE}'"
                            )
                            .isSuccess
                if (isWritten) {
                    mirrorSharedFile(Paths.SHARED_CONFIG_DIR, Paths.SHARED_GLOBAL_CONFIG_FILE, content)
                    onPersisted?.invoke()
                    if (isFileMonitorEnabled != null || retentionSeconds != null) {
                        val isApplied = MonitorService.reloadPolicy()
                        if (!isApplied) return@withContext false
                        publishMonitorEnabled(globalJson.get("file_monitor_enabled").asBoolean)
                    }
                }
                isWritten
            }
        }
        currentCoroutineContext().ensureActive()
        return isSaved
    }

    // 确保配置目录存在
    private suspend fun ensureConfigDir(): Boolean {
        val result = RootService.runCommand("mkdir -p ${Paths.CONFIG_DIR}")
        return result.isSuccess
    }

    // 确保应用配置目录存在
    private suspend fun ensureAppsConfigDir(): Boolean {
        val result = RootService.runCommand("mkdir -p ${Paths.APPS_CONFIG_DIR}")
        return result.isSuccess
    }

    // 写入单个应用配置，保留其他用户的配置
    private suspend fun writeAppConfigFile(config: AppRedirectConfig, userId: Int): Boolean {
        val isSaved = appWriteMutex.withLock {
            currentCoroutineContext().ensureActive()
            withContext(NonCancellable) { writeAppConfigFileLocked(config, userId) }
        }
        currentCoroutineContext().ensureActive()
        return isSaved
    }

    // 调用方持有 appWriteMutex，同一批次内的文件不会被另一次保存交错覆盖
    private suspend fun writeAppConfigFileLocked(config: AppRedirectConfig, userId: Int): Boolean =
        withContext(Dispatchers.IO) {
            val path = Paths.appConfigFile(config.packageName)
            val mergedJson = try {
                val existing = RootService.readFile(path)
                if (!existing.isNullOrBlank()) {
                    JsonParser.parseString(existing).asJsonObject
                } else {
                    JsonObject()
                }
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) {
                JsonObject()
            }

            mergedJson.remove("package")
            mergedJson.remove("enabled")
            mergedJson.remove("allowed_real_paths")

            val usersObj = mergedJson.getAsJsonObject("users") ?: JsonObject()
            usersObj.add(userId.toString(), config.toUserJson())
            mergedJson.add("users", usersObj)

            writeAppConfigJson(config.packageName, mergedJson)
        }

    private suspend fun writeAppConfigJson(packageName: String, json: JsonObject): Boolean {
        val path = Paths.appConfigFile(packageName)
        val content = gson.toJson(json) + "\n"
        val isSaved = RootService.writeFile(path, content)
        if (isSaved) {
            mirrorSharedFile(
                Paths.SHARED_APPS_CONFIG_DIR,
                Paths.sharedAppConfigFile(packageName),
                content,
            )
        }
        return isSaved
    }

    private suspend fun mirrorSharedFile(
        parentDir: String,
        path: String,
        content: String,
    ): Boolean {
        RootService.runCommand(
            "mkdir -p '$parentDir' && chmod 755 '${Paths.SHARED_CONFIG_DIR}' '$parentDir'"
        )
        val temporary = "$path.tmp"
        val isSaved =
            RootService.writeFile(temporary, content) &&
                RootService.runCommand(
                        "chmod 644 '$temporary' && (chcon u:object_r:shell_data_file:s0 '$temporary' 2>/dev/null || true) && mv -f '$temporary' '$path'"
                    )
                    .isSuccess
        if (!isSaved) Logger.warn("Mirror shared config failed: $path")

        return isSaved
    }

    private data class GlobalConfig(
        val isFileMonitorEnabled: Boolean = true,
        val isFuseFixerEnabled: Boolean = false,
        val fileMonitorRetentionSeconds: Long = 604800L,
    )

    companion object {
        private val monitorEnabledState = MutableStateFlow<Boolean?>(null)
        val monitorEnabled = monitorEnabledState.asStateFlow()

        fun publishMonitorEnabled(isEnabled: Boolean) {
            monitorEnabledState.value = isEnabled
        }

        internal fun updateGlobalConfig(
            existing: String?,
            isMonitorEnabled: Boolean? = null,
            isFuseFixerEnabled: Boolean? = null,
            retentionSeconds: Long? = null,
        ): JsonObject {
            val json = if (existing.isNullOrBlank()) JsonObject() else JsonParser.parseString(existing).asJsonObject
            if (isMonitorEnabled != null || !json.has("file_monitor_enabled")) {
                json.addProperty("file_monitor_enabled", isMonitorEnabled ?: true)
            }
            if (isFuseFixerEnabled != null || !json.has("fuse_fixer_enabled")) {
                json.addProperty("fuse_fixer_enabled", isFuseFixerEnabled ?: false)
            }
            if (retentionSeconds != null) json.addProperty("file_monitor_retention_seconds", retentionSeconds)
            return json
        }

        private val globalWriteMutex = Mutex()
        private val appWriteMutex = Mutex()
        val MONITOR_RETENTION_OPTIONS =
            listOf(3600L, 21600L, 86400L, 259200L, 604800L, 2592000L, 0L)
    }
}
