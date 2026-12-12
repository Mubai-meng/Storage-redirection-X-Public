package com.storage.redirect.x.ui.page

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.storage.redirect.x.data.model.FileMonitorEntry
import com.storage.redirect.x.data.model.MonitorAggregation
import com.storage.redirect.x.data.repository.ConfigRepository
import com.storage.redirect.x.data.repository.FileMonitorRepository
import com.storage.redirect.x.data.repository.MonitorPage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val MONITOR_WINDOW_LIMIT = 5000

data class FileMonitorUiState(
    val isLoading: Boolean = true,
    val entries: List<FileMonitorEntry> = emptyList(),
    val searchQuery: String = "",
    val isMonitoringEnabled: Boolean = true,
    val opTypeIndex: Int = 0,
    val hasMore: Boolean = false,
    val isLoadingMore: Boolean = false,
    val lostRecords: Long = 0,
    val writeErrors: Long = 0,
    val hasLoadError: Boolean = false,
    val isDaemonStale: Boolean = false,
)

class FileMonitorViewModel(
    private val monitorRepo: FileMonitorRepository = FileMonitorRepository()
) : ViewModel() {
    private val _uiState = MutableStateFlow(FileMonitorUiState())
    val uiState: StateFlow<FileMonitorUiState> = _uiState.asStateFlow()
    private var refreshJob: Job? = null
    private var loadMoreJob: Job? = null
    private var rawEntries: List<FileMonitorEntry> = emptyList()
    private var before = 0L
    private var after = 0L
    private var generation: String? = null
    private var isHistoryWindow = false
    private var isQueriesActive = false
    private val pagingMutex = Mutex()

    init {
        viewModelScope.launch {
            ConfigRepository.monitorEnabled.filterNotNull().collect { isEnabled ->
                _uiState.update { it.copy(isMonitoringEnabled = isEnabled) }
            }
        }
    }

    fun setQueriesActive(isActive: Boolean) {
        isQueriesActive = isActive
        if (!isActive) cancelQueries()
    }

    fun cancelQueries() {
        refreshJob?.cancel()
        loadMoreJob?.cancel()
        _uiState.update { it.copy(isLoadingMore = false) }
    }

    fun refresh(isSilent: Boolean = false) {
        if (!isQueriesActive) return
        if (isSilent && (refreshJob?.isActive == true || loadMoreJob?.isActive == true)) return
        if (!isSilent) cancelQueries()
        refreshJob = viewModelScope.launch {
            if (!isSilent) _uiState.update { it.copy(isLoading = true, isLoadingMore = false) }
            pagingMutex.withLock {
                if (isSilent && isHistoryWindow) {
                    val status = monitorRepo.loadPage(lineCount = 1)
                    if (status == null) {
                        publishFailure()
                        return@withLock
                    }
                    if (status.generation == generation && status.sequence >= after) {
                        publishHealth(status)
                        return@withLock
                    }
                }
                val isIncremental = isSilent && !isHistoryWindow && generation != null && after > 0
                var page = monitorRepo.loadPage(after = if (isIncremental) after else 0)
                if (page == null) {
                    publishFailure()
                    return@withLock
                }
                var shouldReset = !isIncremental
                if (isIncremental && (page.generation != generation || page.sequence < after)) {
                    page = monitorRepo.loadPage()
                    if (page == null) {
                        publishFailure()
                        return@withLock
                    }
                    shouldReset = true
                }
                val fresh = page.entries
                if (shouldReset) isHistoryWindow = false
                if (shouldReset || fresh.isNotEmpty()) {
                    val previous = if (shouldReset) emptyList() else rawEntries
                    val merged = withContext(Dispatchers.Default) {
                        (fresh + previous).distinctBy { it.sequence }.sortedByDescending { it.sequence }
                    }
                    val retained = merged.take(MONITOR_WINDOW_LIMIT)
                    val hasMore = if (shouldReset) page.hasMore else _uiState.value.hasMore || merged.size > retained.size
                    publishEntries(retained, hasMore)
                }
                generation = page.generation
                after = if (page.hasMore && !shouldReset) fresh.maxOfOrNull { it.sequence } ?: after else page.sequence
                publishHealth(page)
            }
        }
    }

    private suspend fun publishEntries(entries: List<FileMonitorEntry>, hasMore: Boolean) {
        val grouped = withContext(Dispatchers.Default) { MonitorAggregation.group(entries) }
        rawEntries = entries
        before = entries.lastOrNull()?.sequence ?: 0L
        _uiState.update { it.copy(entries = grouped, hasMore = hasMore) }
    }

    private fun publishHealth(page: MonitorPage) {
        ConfigRepository.publishMonitorEnabled(page.isMonitoringEnabled)
        _uiState.update {
            it.copy(
                isLoading = false,
                isLoadingMore = false,
                lostRecords = page.lost,
                writeErrors = page.writeErrors,
                hasLoadError = false,
                isDaemonStale = page.daemonUpdatedMs == 0L ||
                    System.currentTimeMillis() - page.daemonUpdatedMs > 15000,
            )
        }
    }

    private fun publishFailure() {
        _uiState.update { it.copy(isLoading = false, isLoadingMore = false, hasLoadError = true) }
    }

    fun clear() {
        cancelQueries()
        viewModelScope.launch {
            _uiState.update { it.copy(isLoading = true) }
            pagingMutex.withLock {
                if (!monitorRepo.clear()) {
                    publishFailure()
                    return@launch
                }
                rawEntries = emptyList()
                before = 0L
                after = 0L
                generation = null
                isHistoryWindow = false
                _uiState.update { it.copy(entries = emptyList(), hasMore = false) }
            }
            refresh()
        }
    }

    fun loadMore() {
        val state = _uiState.value
        if (!isQueriesActive || !state.hasMore || state.isLoading || state.isLoadingMore || loadMoreJob?.isActive == true) return
        loadMoreJob = viewModelScope.launch {
            _uiState.update { it.copy(isLoadingMore = true) }
            pagingMutex.withLock {
                val page = monitorRepo.loadPage(before = before)
                if (page == null) {
                    publishFailure()
                    return@withLock
                }
                if (generation != null && (page.generation != generation || page.sequence < after)) {
                    generation = null
                    refresh()
                    return@withLock
                }
                val previous = rawEntries
                val merged = withContext(Dispatchers.Default) {
                    (previous + page.entries).distinctBy { it.sequence }.sortedByDescending { it.sequence }
                }
                // 向更早记录移动窗口，静默刷新只更新健康状态，显式刷新返回最新记录。
                isHistoryWindow = isHistoryWindow || merged.size > MONITOR_WINDOW_LIMIT
                publishEntries(merged.takeLast(MONITOR_WINDOW_LIMIT), page.hasMore && merged.size > previous.size)
                generation = page.generation
                publishHealth(page)
            }
        }
    }

    fun updateSearchQuery(value: String) {
        _uiState.update { it.copy(searchQuery = value) }
    }

    fun updateOpTypeIndex(index: Int) {
        _uiState.update { it.copy(opTypeIndex = index) }
    }

    fun resetFilters() {
        _uiState.update { it.copy(searchQuery = "", opTypeIndex = 0) }
    }
}
