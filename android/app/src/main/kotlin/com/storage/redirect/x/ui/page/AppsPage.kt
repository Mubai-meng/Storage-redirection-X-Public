package com.storage.redirect.x.ui.page

import android.content.pm.PackageManager
import android.graphics.drawable.Drawable
import android.util.LruCache
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.drawable.toBitmap
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.storage.redirect.x.R
import com.storage.redirect.x.data.cache.AppPreferences
import com.storage.redirect.x.data.cache.InstalledAppsCache
import com.storage.redirect.x.data.model.AppInfo
import com.storage.redirect.x.data.model.RedirectConfig
import com.storage.redirect.x.data.model.RedirectTemplate
import com.storage.redirect.x.data.repository.ConfigRepository
import com.storage.redirect.x.data.repository.SharedUidRepository
import com.storage.redirect.x.data.repository.TemplateApplyMode
import com.storage.redirect.x.data.repository.TemplateRepository
import com.storage.redirect.x.data.service.RootService
import com.storage.redirect.x.data.service.SystemUser
import com.storage.redirect.x.ui.navigation.LocalPageActive
import com.storage.redirect.x.util.Logger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private enum class SortMode { NAME, INSTALL_TIME }

private const val PREF_SHOW_SYSTEM_APPS = "apps_show_system"
private const val PREF_REDIRECTED_FIRST = "apps_redirected_first"
private const val PREF_SORT_MODE = "apps_sort_mode"
private const val ICON_CACHE_SIZE = 96

internal data class AppsPageData(
    val isLoading: Boolean,
    val isRefreshing: Boolean,
    val filteredApps: List<AppInfo>,
    val listState: LazyListState,
    val icons: Map<String, Drawable>,
    val redirectedPackages: List<String>,
    val selectedApps: List<AppInfo>,
    val isBatchMode: Boolean,
    val searchQuery: String,
    val showSystemApps: Boolean,
    val redirectedFirst: Boolean,
    val isSortByName: Boolean,
    val systemUsers: List<SystemUser>,
    val currentUserIndex: Int,
    val templates: List<RedirectTemplate>,
    val selectedTemplate: RedirectTemplate?,
    val sharedPackages: List<String>,
    val sharedUidPackages: Set<String>,
    val selectedBatchCount: Int,
    val bottomInnerPadding: Dp,
)

internal data class AppsPageDialogState(
    val showUserMenu: MutableState<Boolean>,
    val showFilterMenu: MutableState<Boolean>,
    val showTemplatePicker: MutableState<Boolean>,
    val showApplyModeDialog: MutableState<Boolean>,
    val showSharedUidConfirmDialog: MutableState<Boolean>,
    val showRestoreRulesDialog: MutableState<Boolean>,
)

internal data class AppsPageActions(
    val onSearchChange: (String) -> Unit,
    val onRefresh: () -> Unit,
    val onUserSelected: (Int) -> Unit,
    val onSortByName: () -> Unit,
    val onSortByInstallTime: () -> Unit,
    val onToggleSystemApps: () -> Unit,
    val onToggleRedirectedFirst: () -> Unit,
    val onAppClick: (AppInfo) -> Unit,
    val onAppLongClick: (AppInfo) -> Unit,
    val onCancelBatch: () -> Unit,
    val onSelectAll: () -> Unit,
    val onInvertSelection: () -> Unit,
    val onOpenTemplates: () -> Unit,
    val onShowTemplatePicker: () -> Unit,
    val onShowRestoreRules: () -> Unit,
    val onConfirmRestoreRules: () -> Unit,
    val onTemplateSelected: (RedirectTemplate) -> Unit,
    val onApplyModeSelected: (TemplateApplyMode) -> Unit,
    val onConfirmSharedApply: () -> Unit,
    val onDismissTemplatePicker: () -> Unit,
    val onDismissApplyMode: () -> Unit,
    val onDismissSharedConfirm: () -> Unit,
)

@Composable
internal fun AppIcon(
    drawable: Drawable?,
    modifier: Modifier = Modifier,
    placeholderColor: Color,
) {
    if (drawable != null) {
        val bitmap = remember(drawable) {
            drawable.toBitmap(72, 72).asImageBitmap()
        }
        Image(
            bitmap = bitmap,
            contentDescription = null,
            modifier = modifier,
        )
    } else {
        Box(
            modifier = modifier
                .clip(CircleShape)
                .background(placeholderColor),
        )
    }
}

@Composable
fun AppsPage(
    onAppClick: (String, String, Int) -> Unit = { _, _, _ -> },
    configVersion: Int = 0,
    bottomInnerPadding: Dp = 0.dp,
    onMenuStateChange: (Boolean) -> Unit = {},
    onBatchModeChange: (Boolean) -> Unit = {},
    onTemplatesClick: () -> Unit = {},
    isActive: Boolean = true,
) {
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val configRepo = remember { ConfigRepository() }
    val sharedUidRepo = remember { SharedUidRepository() }
    val templateRepo = remember { TemplateRepository() }
    val scope = rememberCoroutineScope()
    val lifecycleOwner = LocalLifecycleOwner.current
    val isPageActive = isActive && LocalPageActive.current
    val currentAndroidUserId = android.os.Process.myUid() / 100000

    var isLoading by remember { mutableStateOf(isPageActive) }
    var isRefreshing by remember { mutableStateOf(false) }
    var apps by remember { mutableStateOf<List<AppInfo>>(emptyList()) }
    var icons by remember { mutableStateOf<Map<String, Drawable>>(emptyMap()) }
    val iconCache = remember { LruCache<String, Drawable>(ICON_CACHE_SIZE) }
    var iconGeneration by remember { mutableIntStateOf(0) }
    val appsByUser = remember { mutableMapOf<Int, List<AppInfo>>() }
    val scanMutex = remember { Mutex() }
    var scanJob by remember { mutableStateOf<Job?>(null) }
    var scanGeneration by remember { mutableIntStateOf(0) }
    var config by remember { mutableStateOf(RedirectConfig()) }
    var templates by remember { mutableStateOf<List<RedirectTemplate>>(emptyList()) }
    val selectedAppsForBatch = remember { mutableStateListOf<AppInfo>() }
    var selectedTemplateForApply by remember { mutableStateOf<RedirectTemplate?>(null) }
    var pendingApplyMode by remember { mutableStateOf<TemplateApplyMode?>(null) }
    val showTemplatePicker = remember { mutableStateOf(false) }
    val showApplyModeDialog = remember { mutableStateOf(false) }
    val showSharedUidConfirmDialog = remember { mutableStateOf(false) }
    val showRestoreRulesDialog = remember { mutableStateOf(false) }
    var sharedPackagesForSelectedApp by remember { mutableStateOf<List<String>>(emptyList()) }
    var sharedUidPackageSet by remember { mutableStateOf<Set<String>>(emptySet()) }
    var pendingTemplateSaveJob by remember { mutableStateOf<Job?>(null) }
    var searchQuery by remember { mutableStateOf("") }
    val isBatchSelectionMode = selectedAppsForBatch.isNotEmpty()

    var showSystemApps by remember {
        mutableStateOf(AppPreferences.getBoolean(PREF_SHOW_SYSTEM_APPS, false))
    }
    var redirectedFirst by remember {
        mutableStateOf(AppPreferences.getBoolean(PREF_REDIRECTED_FIRST, true))
    }
    var sortMode by remember {
        val saved = AppPreferences.getString(PREF_SORT_MODE, SortMode.NAME.name)
        mutableStateOf(runCatching { SortMode.valueOf(saved) }.getOrDefault(SortMode.NAME))
    }

    var systemUsers by remember { mutableStateOf(listOf(SystemUser(currentAndroidUserId, "Owner"))) }
    var currentUserIndex by remember { mutableIntStateOf(0) }
    val showUserMenu = remember { mutableStateOf(false) }
    val showFilterMenu = remember { mutableStateOf(false) }
    val appListState = rememberLazyListState()

    BackHandler(enabled = isBatchSelectionMode) {
        selectedAppsForBatch.clear()
    }

    LaunchedEffect(isBatchSelectionMode) {
        onBatchModeChange(isBatchSelectionMode)
    }

    LaunchedEffect(
        showUserMenu.value,
        showFilterMenu.value,
        showTemplatePicker.value,
        showApplyModeDialog.value,
        showSharedUidConfirmDialog.value,
        showRestoreRulesDialog.value,
    ) {
        onMenuStateChange(
            showUserMenu.value ||
                showFilterMenu.value ||
                showTemplatePicker.value ||
                showApplyModeDialog.value ||
                showSharedUidConfirmDialog.value ||
                showRestoreRulesDialog.value,
        )
    }

    suspend fun loadAppsForUser(userId: Int, forceReload: Boolean): List<AppInfo> {
        if (userId == currentAndroidUserId) {
            return InstalledAppsCache.getSnapshot(context.packageManager, forceReload)
                .apps(context.packageManager)
                .filterNot { it.packageName == context.packageName }
        }
        val cached = appsByUser[userId]
        if (!forceReload && cached != null) return cached
        return listAppsForUser(userId, context.packageName)
    }

    suspend fun loadApps(generation: Int, forceReload: Boolean) = scanMutex.withLock {
        val startedAt = android.os.SystemClock.elapsedRealtime()
        val requestedUserId = systemUsers[currentUserIndex].id
        coroutineScope {
            val usersDeferred = async(Dispatchers.IO) { RootService.getSystemUsers(forceReload) }
            val sharedUidDeferred = async(Dispatchers.IO) { sharedUidRepo.load(forceReload) }
            val configDeferred = async { configRepo.load(requestedUserId) }
            val templatesDeferred = async { templateRepo.loadTemplates() }
            val appsDeferred = async(Dispatchers.IO) { loadAppsForUser(requestedUserId, forceReload) }

            val loadedUsers = usersDeferred.await()
            val userIndex = loadedUsers.indexOfFirst { it.id == requestedUserId }.takeIf { it >= 0 } ?: 0
            val targetUserId = loadedUsers[userIndex].id
            val loadedApps = if (targetUserId == requestedUserId) {
                appsDeferred.await()
            } else {
                appsDeferred.cancel()
                loadAppsForUser(targetUserId, forceReload)
            }
            val loadedConfig = if (targetUserId == requestedUserId) {
                configDeferred.await()
            } else {
                configDeferred.cancel()
                configRepo.load(targetUserId)
            }
            val loadedTemplates = templatesDeferred.await()
            sharedUidDeferred.await()
            currentCoroutineContext().ensureActive()
            if (generation != scanGeneration) return@coroutineScope
            appsByUser[targetUserId] = loadedApps
            systemUsers = loadedUsers
            currentUserIndex = userIndex
            config = loadedConfig
            templates = loadedTemplates
            sharedUidPackageSet = sharedUidRepo.allSharedUidPackages()
            apps = loadedApps
            if (forceReload) {
                iconCache.evictAll()
                icons = emptyMap()
                iconGeneration++
            }
            Logger.debug(
                "Apps loaded: count=${loadedApps.size} user=$targetUserId " +
                    "elapsed_ms=${android.os.SystemClock.elapsedRealtime() - startedAt}",
            )
        }
    }

    fun startScan(
        forceReload: Boolean = false,
        isSkeletonVisible: Boolean = apps.isEmpty(),
        resetScroll: Boolean = false,
    ) {
        val generation = ++scanGeneration
        scanJob?.cancel()
        isLoading = isSkeletonVisible
        isRefreshing = forceReload
        scanJob = scope.launch {
            try {
                loadApps(generation, forceReload)
                if (generation == scanGeneration && resetScroll) appListState.scrollToItem(0)
            } finally {
                if (generation == scanGeneration) {
                    isLoading = false
                    isRefreshing = false
                }
            }
        }
    }

    LaunchedEffect(isPageActive, lifecycleOwner, configVersion) {
        if (!isPageActive) return@LaunchedEffect
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            try {
                startScan()
                awaitCancellation()
            } finally {
                scanGeneration++
                scanJob?.cancel()
                isLoading = false
                isRefreshing = false
            }
        }
    }

    val appsByPackage = remember(apps) { apps.associateBy { it.packageName } }
    LaunchedEffect(isPageActive, lifecycleOwner, appsByPackage, iconGeneration) {
        if (!isPageActive) return@LaunchedEffect
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            snapshotFlow {
                appListState.layoutInfo.visibleItemsInfo.mapNotNull { item ->
                    (item.key as? String)?.takeIf { appsByPackage[it]?.userId == currentAndroidUserId }
                }.take(ICON_CACHE_SIZE)
            }.collectLatest { packages ->
                icons = withContext(Dispatchers.IO) {
                    packages.mapNotNull { packageName ->
                        currentCoroutineContext().ensureActive()
                        val drawable = iconCache.get(packageName) ?: try {
                            context.packageManager.getApplicationIcon(packageName).also {
                                currentCoroutineContext().ensureActive()
                                iconCache.put(packageName, it)
                            }
                        } catch (_: PackageManager.NameNotFoundException) {
                            null
                        }
                        drawable?.let { packageName to it }
                    }.toMap()
                }
            }
        }
    }

    fun reloadConfig(userIndex: Int) {
        currentUserIndex = userIndex
        selectedAppsForBatch.clear()
        apps = emptyList()
        icons = emptyMap()
        startScan(isSkeletonVisible = true, resetScroll = true)
    }

    fun refreshApps() {
        if (isRefreshing) return
        searchQuery = ""
        startScan(forceReload = true, isSkeletonVisible = false, resetScroll = true)
    }

    fun saveConfigForTemplate(newConfig: RedirectConfig, affectedPackages: Set<String>, onSaved: (Boolean) -> Unit) {
        val previousConfig = config
        config = newConfig
        pendingTemplateSaveJob?.cancel()
        pendingTemplateSaveJob = scope.launch {
            val saved = configRepo.saveAppConfigs(newConfig, affectedPackages)
            if (!saved) {
                config = previousConfig
            }
            onSaved(saved)
        }
    }

    fun requestTemplateApply(template: RedirectTemplate, mode: TemplateApplyMode) {
        val targetApps = selectedAppsForBatch.toList()
        if (targetApps.isEmpty()) return

        selectedTemplateForApply = template
        pendingApplyMode = mode
        val sharedPackages = targetApps
            .flatMap { sharedUidRepo.getSharedPackages(it.packageName) }
            .distinct()
            .filterNot { packageName -> targetApps.any { it.packageName == packageName } }
        sharedPackagesForSelectedApp = sharedPackages
        if (sharedPackages.isNotEmpty()) {
            showSharedUidConfirmDialog.value = true
            return
        }

        var nextConfig = config
        val affectedPackages = linkedSetOf<String>()
        for (targetApp in targetApps) {
            val result = templateRepo.applyTemplate(nextConfig, targetApp.packageName, emptyList(), template, mode)
            nextConfig = result.config
            affectedPackages.addAll(result.affectedPackages)
        }
        selectedAppsForBatch.clear()
        selectedTemplateForApply = null
        pendingApplyMode = null
        saveConfigForTemplate(nextConfig, affectedPackages) { saved ->
            Toast.makeText(
                context,
                if (saved) R.string.apps_template_apply_success else R.string.rule_config_save_failed,
                Toast.LENGTH_SHORT,
            ).show()
        }
    }

    fun confirmRestoreRulesForBatch() {
        val targets = selectedAppsForBatch.toList()
        if (targets.isEmpty()) {
            showRestoreRulesDialog.value = false
            return
        }
        var nextConfig = config
        val affectedPackages = linkedSetOf<String>()
        for (app in targets) {
            val current = nextConfig.getAppConfig(app.packageName) ?: continue
            if (current.allowedRealPaths.isEmpty() && current.pathMappings.isEmpty()) continue
            val cleared = current.copy(allowedRealPaths = emptyList(), pathMappings = emptyList())
            nextConfig = nextConfig.updateAppConfig(cleared)
            affectedPackages.add(app.packageName)
        }
        showRestoreRulesDialog.value = false
        selectedAppsForBatch.clear()
        if (affectedPackages.isEmpty()) {
            Toast.makeText(context, R.string.apps_restore_rules_success, Toast.LENGTH_SHORT).show()
            return
        }
        saveConfigForTemplate(nextConfig, affectedPackages) { saved ->
            Toast.makeText(
                context,
                if (saved) R.string.apps_restore_rules_success else R.string.rule_config_save_failed,
                Toast.LENGTH_SHORT,
            ).show()
        }
    }

    fun confirmSharedUidApply() {
        val targetApps = selectedAppsForBatch.toList()
        if (targetApps.isEmpty()) return
        val template = selectedTemplateForApply ?: return
        val mode = pendingApplyMode ?: return
        var nextConfig = config
        val affectedPackages = linkedSetOf<String>()
        for (targetApp in targetApps) {
            val sharedPackages = sharedUidRepo.getSharedPackages(targetApp.packageName)
            val result = templateRepo.applyTemplate(nextConfig, targetApp.packageName, sharedPackages, template, mode)
            nextConfig = result.config
            affectedPackages.addAll(result.affectedPackages)
        }
        showSharedUidConfirmDialog.value = false
        selectedAppsForBatch.clear()
        selectedTemplateForApply = null
        pendingApplyMode = null
        saveConfigForTemplate(nextConfig, affectedPackages) { saved ->
            Toast.makeText(
                context,
                if (saved) R.string.apps_template_apply_success else R.string.rule_config_save_failed,
                Toast.LENGTH_SHORT,
            ).show()
        }
    }

    val sortedApps = remember(apps, sortMode) {
        when (sortMode) {
            SortMode.NAME -> apps.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.appName })
            SortMode.INSTALL_TIME -> apps.sortedByDescending { it.firstInstallTime }
        }
    }
    val redirectedPackages = remember(config.redirectApps) { config.redirectApps.toHashSet() }
    val filteredApps = remember(
        sortedApps,
        searchQuery,
        showSystemApps,
        redirectedFirst,
        sortMode,
        config.redirectApps,
    ) {
        var list = sortedApps
        if (!showSystemApps) {
            // 已启用重定向的系统应用始终显示，避免隐藏后无法查看或关闭其配置
            list = list.filterNot { it.isSystemApp && it.packageName !in redirectedPackages }
        }
        if (searchQuery.isNotBlank()) {
            list = list.filter {
                it.appName.contains(searchQuery, ignoreCase = true) ||
                    it.packageName.contains(searchQuery, ignoreCase = true)
            }
        }
        if (redirectedFirst) {
            val (redirected, others) = list.partition { it.packageName in redirectedPackages }
            redirected + others
        } else {
            list
        }
    }

    val data = AppsPageData(
        isLoading = isLoading,
        isRefreshing = isRefreshing,
        filteredApps = filteredApps,
        listState = appListState,
        icons = icons,
        redirectedPackages = config.redirectApps,
        selectedApps = selectedAppsForBatch,
        isBatchMode = isBatchSelectionMode,
        searchQuery = searchQuery,
        showSystemApps = showSystemApps,
        redirectedFirst = redirectedFirst,
        isSortByName = sortMode == SortMode.NAME,
        systemUsers = systemUsers,
        currentUserIndex = currentUserIndex,
        templates = templates,
        selectedTemplate = selectedTemplateForApply,
        sharedPackages = sharedPackagesForSelectedApp,
        sharedUidPackages = sharedUidPackageSet,
        selectedBatchCount = selectedAppsForBatch.size,
        bottomInnerPadding = bottomInnerPadding,
    )
    val dialogs = AppsPageDialogState(
        showUserMenu = showUserMenu,
        showFilterMenu = showFilterMenu,
        showTemplatePicker = showTemplatePicker,
        showApplyModeDialog = showApplyModeDialog,
        showSharedUidConfirmDialog = showSharedUidConfirmDialog,
        showRestoreRulesDialog = showRestoreRulesDialog,
    )
    val actions = AppsPageActions(
        onSearchChange = { searchQuery = it },
        onRefresh = { refreshApps() },
        onUserSelected = { index ->
            showUserMenu.value = false
            if (index != currentUserIndex) reloadConfig(index)
        },
        onSortByName = {
            showFilterMenu.value = false
            if (sortMode != SortMode.NAME) {
                sortMode = SortMode.NAME
                AppPreferences.put(PREF_SORT_MODE, SortMode.NAME.name)
                scope.launch { appListState.scrollToItem(0) }
            }
        },
        onSortByInstallTime = {
            showFilterMenu.value = false
            if (sortMode != SortMode.INSTALL_TIME) {
                sortMode = SortMode.INSTALL_TIME
                AppPreferences.put(PREF_SORT_MODE, SortMode.INSTALL_TIME.name)
                scope.launch { appListState.scrollToItem(0) }
            }
        },
        onToggleSystemApps = {
            showSystemApps = !showSystemApps
            AppPreferences.put(PREF_SHOW_SYSTEM_APPS, showSystemApps)
            showFilterMenu.value = false
        },
        onToggleRedirectedFirst = {
            redirectedFirst = !redirectedFirst
            AppPreferences.put(PREF_REDIRECTED_FIRST, redirectedFirst)
            showFilterMenu.value = false
        },
        onAppClick = { app ->
            focusManager.clearFocus()
            if (isBatchSelectionMode) {
                if (selectedAppsForBatch.any { it.packageName == app.packageName }) {
                    selectedAppsForBatch.removeAll { it.packageName == app.packageName }
                } else {
                    selectedAppsForBatch.add(app)
                }
            } else {
                onAppClick(app.packageName, app.appName, systemUsers[currentUserIndex].id)
            }
        },
        onAppLongClick = { app ->
            focusManager.clearFocus()
            if (selectedAppsForBatch.none { it.packageName == app.packageName }) {
                selectedAppsForBatch.add(app)
            }
        },
        onCancelBatch = { selectedAppsForBatch.clear() },
        onSelectAll = {
            val selectedPackages = selectedAppsForBatch.mapTo(hashSetOf()) { it.packageName }
            selectedAppsForBatch.addAll(filteredApps.filterNot { it.packageName in selectedPackages })
        },
        onInvertSelection = {
            val selectedKeys = selectedAppsForBatch.map { it.packageName }.toHashSet()
            val newSelection = filteredApps.filterNot { it.packageName in selectedKeys }
            selectedAppsForBatch.clear()
            selectedAppsForBatch.addAll(newSelection)
        },
        onOpenTemplates = onTemplatesClick,
        onShowTemplatePicker = {
            scope.launch {
                templates = templateRepo.loadTemplates()
                showTemplatePicker.value = true
            }
        },
        onShowRestoreRules = { showRestoreRulesDialog.value = true },
        onConfirmRestoreRules = { confirmRestoreRulesForBatch() },
        onTemplateSelected = { template ->
            selectedTemplateForApply = template
            showTemplatePicker.value = false
            showApplyModeDialog.value = true
        },
        onApplyModeSelected = { mode ->
            selectedTemplateForApply?.let { template ->
                showApplyModeDialog.value = false
                requestTemplateApply(template, mode)
            }
        },
        onConfirmSharedApply = { confirmSharedUidApply() },
        onDismissTemplatePicker = { showTemplatePicker.value = false },
        onDismissApplyMode = {
            showApplyModeDialog.value = false
            selectedTemplateForApply = null
            pendingApplyMode = null
        },
        onDismissSharedConfirm = {
            showSharedUidConfirmDialog.value = false
            selectedTemplateForApply = null
            pendingApplyMode = null
        },
    )

    AppsPageMiuix(data = data, dialogs = dialogs, actions = actions)
}

// 包路径不能区分更新后的系统应用，系统标记按该用户的 PackageManager 结果查询
private suspend fun listAppsForUser(userId: Int, selfPackage: String): List<AppInfo> {
    val marker = "@@SRX_SYSTEM@@"
    val result = RootService.runCommand(
        "pm list packages -f --user $userId; echo '$marker'; pm list packages -s --user $userId",
        timeoutMillis = 30_000L,
        isCancellable = true,
    )
    if (!result.isSuccess) return emptyList()
    val systemPackages = result.stdout.substringAfter(marker).lineSequence()
        .map { it.removePrefix("package:").trim() }
        .filter { it.isNotEmpty() }
        .toHashSet()
    return result.stdout.substringBefore(marker).lineSequence()
        .mapNotNull { line ->
            val packageName = line.substringAfterLast('=').trim()
            if (packageName.isEmpty() || packageName == selfPackage) return@mapNotNull null
            AppInfo(
                packageName = packageName,
                appName = packageName,
                isSystemApp = packageName in systemPackages,
                userId = userId,
            )
        }
        .sortedBy { it.appName.lowercase() }
        .toList()
}
