package com.storage.redirect.x.ui.page

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.storage.redirect.x.data.model.FileMonitorEntry
import com.storage.redirect.x.data.model.MonitorAggregation
import com.storage.redirect.x.data.repository.ConfigRepository
import com.storage.redirect.x.data.repository.FileMonitorRepository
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
    // 已加载的原始记录（新到旧）与更早记录的游标，合并后再交给界面聚合
    private var rawEntries: List<FileMonitorEntry> = emptyList()
    private var before = 0L
    private var hasLoadedMore = false
    private val pagingMutex = Mutex()

    init {
        refresh()
        viewModelScope.launch {
            ConfigRepository.monitorEnabled.filterNotNull().collect { isEnabled ->
                _uiState.update { it.copy(isMonitoringEnabled = isEnabled) }
            }
        }
    }

    fun refresh(isSilent: Boolean = false) {
        // 静默刷新只补最新一页，避免与翻页请求互相覆盖
        if (isSilent) {
            if (refreshJob?.isActive == true) return
        } else {
            refreshJob?.cancel()
            loadMoreJob?.cancel()
        }
        refreshJob = viewModelScope.launch {
            if (!isSilent) {
                _uiState.update { it.copy(isLoading = true, isLoadingMore = false) }
            }
            val page = monitorRepo.loadPage()
            if (page == null) {
                if (!isSilent) {
                    _uiState.update { it.copy(isLoading = false, hasLoadError = true) }
                }
                return@launch
            }
            ConfigRepository.publishMonitorEnabled(page.isMonitoringEnabled)
            pagingMutex.withLock {
                if (!isSilent) {
                    rawEntries = emptyList()
                    hasLoadedMore = false
                    before = 0L
                }
                val merged = mergeWithLoadedHistory(page.entries)
                val grouped = withContext(Dispatchers.Default) { MonitorAggregation.group(merged) }
                rawEntries = merged
                before = merged.lastOrNull()?.sequence ?: 0L
                _uiState.update {
                    it.copy(
                        entries = grouped,
                        isLoading = false,
                        // 翻页过的列表沿用翻页结果，避免刷新把已加载完的历史又标记成还有更多
                        hasMore = if (hasLoadedMore) it.hasMore else page.hasMore,
                        lostRecords = page.lost,
                        writeErrors = page.writeErrors,
                        hasLoadError = false,
                        isDaemonStale = page.daemonUpdatedMs == 0L ||
                            System.currentTimeMillis() - page.daemonUpdatedMs > 15000,
                    )
                }
            }
        }
    }

    // 最新一页与已加载的更早记录拼接；静默刷新读到空页时保留已翻出的历史
    private fun mergeWithLoadedHistory(fresh: List<FileMonitorEntry>): List<FileMonitorEntry> {
        if (!hasLoadedMore || rawEntries.isEmpty()) return fresh
        if (fresh.isEmpty()) return rawEntries
        val oldestFresh = fresh.minOf { it.sequence }
        return fresh + rawEntries.filter { it.sequence < oldestFresh }
    }

    fun clear() {
        refreshJob?.cancel()
        loadMoreJob?.cancel()
        viewModelScope.launch {
            _uiState.update { it.copy(isLoading = true) }
            pagingMutex.withLock {
                monitorRepo.clear()
                rawEntries = emptyList()
                hasLoadedMore = false
                before = 0L
            }
            // 清空后不能沿用旧历史，否则空页合并会把已删除的记录重新贴回列表
            _uiState.update { it.copy(entries = emptyList(), hasMore = false) }
            refresh(isSilent = false)
        }
    }

    fun loadMore() {
        val state = _uiState.value
        if (!state.hasMore || state.isLoading || state.isLoadingMore) return
        loadMoreJob?.cancel()
        loadMoreJob = viewModelScope.launch {
            _uiState.update { it.copy(isLoadingMore = true) }
            val page = monitorRepo.loadPage(before = before)
            if (page == null) {
                _uiState.update { it.copy(isLoadingMore = false, hasLoadError = true) }
                return@launch
            }
            pagingMutex.withLock {
                // 静默刷新可能已把同一页并入，按 sequence 去重后再拼接
                val known = rawEntries.mapTo(HashSet()) { it.sequence }
                val added = page.entries.filter { known.add(it.sequence) }
                val merged = rawEntries + added
                val grouped = withContext(Dispatchers.Default) { MonitorAggregation.group(merged) }
                rawEntries = merged
                hasLoadedMore = true
                before = merged.lastOrNull()?.sequence ?: before
                _uiState.update {
                    it.copy(
                        entries = grouped,
                        // 整页都是已加载记录说明没有更早的内容了，避免重复点击原地打转
                        hasMore = page.hasMore && added.isNotEmpty(),
                        isLoadingMore = false,
                        hasLoadError = false,
                    )
                }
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
