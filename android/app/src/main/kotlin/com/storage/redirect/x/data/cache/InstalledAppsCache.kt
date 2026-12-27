package com.storage.redirect.x.data.cache

import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Process
import android.os.SystemClock
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.storage.redirect.x.data.model.AppInfo
import com.storage.redirect.x.util.Logger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.util.Locale

private const val LABEL_CACHE_KEY_PREFIX = "installed_app_labels_"
private const val LABEL_CACHE_VERSION = 1
private const val LABEL_LOAD_WORKERS = 4

private data class CachedAppLabel(
    val label: String,
    val lastUpdateTime: Long,
)

private data class AppLabelChunk(
    val apps: List<AppInfo>,
    val labels: Map<String, CachedAppLabel>,
    val cacheHits: Int,
)

class InstalledAppsSnapshot internal constructor(private val packages: List<PackageInfo>) {
    val packageNames: Set<String> = packages.mapTo(hashSetOf()) { it.packageName }
    private val appsMutex = Mutex()
    private var cachedApps: List<AppInfo>? = null

    suspend fun apps(packageManager: PackageManager): List<AppInfo> = withContext(Dispatchers.IO) {
        appsMutex.withLock {
            cachedApps?.let { return@withLock it }
            val startedAt = SystemClock.elapsedRealtime()
            val userId = Process.myUid() / 100000
            val cachedLabels = readCachedLabels(userId)
            val chunkSize = ((packages.size + LABEL_LOAD_WORKERS - 1) / LABEL_LOAD_WORKERS)
                .coerceAtLeast(1)
            val loadedChunks = coroutineScope {
                packages.chunked(chunkSize).map { chunk ->
                    async(Dispatchers.IO) {
                        val labels = HashMap<String, CachedAppLabel>(chunk.size)
                        var cacheHits = 0
                        val apps = chunk.mapNotNull { info ->
                            currentCoroutineContext().ensureActive()
                            val application = info.applicationInfo ?: return@mapNotNull null
                            val cached = cachedLabels[info.packageName]
                            val label = if (cached?.lastUpdateTime == info.lastUpdateTime) {
                                cacheHits++
                                cached.label
                            } else {
                                application.loadLabel(packageManager).toString()
                            }
                            labels[info.packageName] = CachedAppLabel(label, info.lastUpdateTime)
                            AppInfo(
                                packageName = info.packageName,
                                appName = label,
                                isSystemApp = (application.flags and ApplicationInfo.FLAG_SYSTEM) != 0,
                                firstInstallTime = info.firstInstallTime,
                                userId = userId,
                            )
                        }
                        AppLabelChunk(apps, labels, cacheHits)
                    }
                }.awaitAll()
            }
            val apps = loadedChunks.flatMap { it.apps }
            val cacheHits = loadedChunks.sumOf { it.cacheHits }
            if (cacheHits < apps.size) {
                val labels = buildMap {
                    loadedChunks.forEach { putAll(it.labels) }
                }
                writeCachedLabels(userId, labels)
            }
            cachedApps = apps
            Logger.debug(
                "Installed app labels loaded: apps=${apps.size} cache_hits=$cacheHits " +
                    "elapsed_ms=${SystemClock.elapsedRealtime() - startedAt}",
            )
            apps
        }
    }
}

object InstalledAppsCache {
    private const val SNAPSHOT_TTL_MS = 60_000L
    private val snapshotMutex = Mutex()
    @Volatile private var snapshot: InstalledAppsSnapshot? = null
    private var loadedAt = 0L

    suspend fun getSnapshot(
        packageManager: PackageManager,
        forceReload: Boolean = false,
    ): InstalledAppsSnapshot {
        val previousSnapshot = snapshot
        return withContext(Dispatchers.IO) {
            snapshotMutex.withLock {
                val cached = snapshot
                if (cached != null &&
                    ((!forceReload && SystemClock.elapsedRealtime() - loadedAt < SNAPSHOT_TTL_MS) ||
                        (forceReload && cached !== previousSnapshot))
                ) {
                    return@withLock cached
                }
                val loaded = InstalledAppsSnapshot(packageManager.getInstalledPackages(0))
                currentCoroutineContext().ensureActive()
                snapshot = loaded
                loadedAt = SystemClock.elapsedRealtime()
                loaded
            }
        }
    }

    suspend fun preload(packageManager: PackageManager) {
        getSnapshot(packageManager).apps(packageManager)
    }
}

private fun readCachedLabels(userId: Int): Map<String, CachedAppLabel> {
    val content = AppPreferences.getString(LABEL_CACHE_KEY_PREFIX + userId)
    if (content.isEmpty()) return emptyMap()
    return try {
        val root = JsonParser.parseString(content).asJsonObject
        if (root.get("version")?.asInt != LABEL_CACHE_VERSION) return emptyMap()
        if (root.get("locale")?.asString != Locale.getDefault().toLanguageTag()) return emptyMap()
        val labels = root.getAsJsonObject("labels") ?: return emptyMap()
        labels.entrySet().mapNotNull { entry ->
            val item = entry.value.asJsonObject
            val label = item.get("label")?.asString ?: return@mapNotNull null
            val lastUpdateTime = item.get("updated")?.asLong ?: return@mapNotNull null
            entry.key to CachedAppLabel(label, lastUpdateTime)
        }.toMap()
    } catch (_: RuntimeException) {
        emptyMap()
    }
}

private fun writeCachedLabels(userId: Int, labels: Map<String, CachedAppLabel>) {
    val root = JsonObject()
    root.addProperty("version", LABEL_CACHE_VERSION)
    root.addProperty("locale", Locale.getDefault().toLanguageTag())
    val labelsJson = JsonObject()
    for ((packageName, cached) in labels) {
        val item = JsonObject()
        item.addProperty("label", cached.label)
        item.addProperty("updated", cached.lastUpdateTime)
        labelsJson.add(packageName, item)
    }
    root.add("labels", labelsJson)
    AppPreferences.put(LABEL_CACHE_KEY_PREFIX + userId, root.toString())
}
