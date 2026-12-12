package com.storage.redirect.x.data.cache

import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Process
import android.os.SystemClock
import com.storage.redirect.x.data.model.AppInfo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

class InstalledAppsSnapshot internal constructor(private val packages: List<PackageInfo>) {
    val packageNames: Set<String> = packages.mapTo(hashSetOf()) { it.packageName }
    private val appsMutex = Mutex()
    private var cachedApps: List<AppInfo>? = null

    suspend fun apps(packageManager: PackageManager): List<AppInfo> = withContext(Dispatchers.IO) {
        appsMutex.withLock {
            cachedApps?.let { return@withLock it }
            val userId = Process.myUid() / 100000
            val apps = packages.mapNotNull { info ->
                currentCoroutineContext().ensureActive()
                val application = info.applicationInfo ?: return@mapNotNull null
                AppInfo(
                    packageName = info.packageName,
                    appName = application.loadLabel(packageManager).toString(),
                    isSystemApp = (application.flags and ApplicationInfo.FLAG_SYSTEM) != 0,
                    firstInstallTime = info.firstInstallTime,
                    userId = userId,
                )
            }
            cachedApps = apps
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
}
