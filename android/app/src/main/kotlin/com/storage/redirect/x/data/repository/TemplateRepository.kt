package com.storage.redirect.x.data.repository

import com.google.gson.GsonBuilder
import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.storage.redirect.x.data.cache.AppPreferences
import com.storage.redirect.x.data.model.AppRedirectConfig
import com.storage.redirect.x.data.model.RedirectConfig
import com.storage.redirect.x.data.model.RedirectTemplate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val KEY_REDIRECT_TEMPLATES = "redirect_templates"

data class TemplateApplyResult(
    val config: RedirectConfig,
    val affectedPackages: Set<String>,
)

enum class TemplateApplyMode {
    Merge,
    Replace,
}

class TemplateRepository {
    private val gson = GsonBuilder().setPrettyPrinting().create()

    suspend fun loadTemplates(): List<RedirectTemplate> = withContext(Dispatchers.IO) {
        templatesMutex.withLock { readTemplates() }
    }

    suspend fun saveTemplate(template: RedirectTemplate): List<RedirectTemplate> = withContext(Dispatchers.IO) {
        templatesMutex.withLock {
            val normalized = template.normalized().copy(updatedAt = System.currentTimeMillis())
            val templates = readTemplates()
                .filter { it.id != normalized.id }
                .plus(normalized)
                .sortedBy { it.name.lowercase() }
            saveTemplates(templates)
            templates
        }
    }

    suspend fun deleteTemplate(templateId: String): List<RedirectTemplate> = withContext(Dispatchers.IO) {
        templatesMutex.withLock {
            val templates = readTemplates().filter { it.id != templateId }
            saveTemplates(templates)
            templates
        }
    }

    fun createTemplateFromApp(name: String, appConfig: AppRedirectConfig): RedirectTemplate {
        return RedirectTemplate(
            name = name,
            allowedRealPaths = appConfig.allowedRealPaths,
            pathMappings = appConfig.pathMappings,
        )
    }

    fun applyTemplate(
        config: RedirectConfig,
        packageName: String,
        sharedPackages: List<String>,
        template: RedirectTemplate,
        mode: TemplateApplyMode,
    ): TemplateApplyResult {
        val affectedPackages = linkedSetOf(packageName)
        affectedPackages.addAll(sharedPackages)

        var result = config
        for (targetPackage in affectedPackages) {
            val existing = result.getAppConfig(targetPackage)
            val current = existing ?: AppRedirectConfig(packageName = targetPackage, isEnabled = true)
            val next = when (mode) {
                TemplateApplyMode.Merge -> current.copy(
                    isEnabled = true,
                    allowedRealPaths = current.allowedRealPaths + template.allowedRealPaths,
                    pathMappings = current.pathMappings + template.pathMappings,
                )
                TemplateApplyMode.Replace -> current.copy(
                    isEnabled = true,
                    allowedRealPaths = template.allowedRealPaths,
                    pathMappings = template.pathMappings,
                )
            }
            result = result.updateAppConfig(next)
        }

        return TemplateApplyResult(result, affectedPackages)
    }

    suspend fun templatesToBackupJson(): JsonArray = withContext(Dispatchers.IO) {
        val array = JsonArray()
        loadTemplates().forEach { array.add(it.toJson()) }
        array
    }

    suspend fun restoreTemplatesFromBackup(backupJson: JsonObject) = withContext(Dispatchers.IO) {
        val templatesElement = backupJson.get("templates") ?: return@withContext
        if (!templatesElement.isJsonArray) return@withContext
        val templates = templatesElement.asJsonArray.mapNotNull { element ->
            try {
                if (element.isJsonObject) RedirectTemplate.fromJson(element.asJsonObject) else null
            } catch (error: CancellationException) {
                throw error
            } catch (_: RuntimeException) {
                null
            }
        }.sortedBy { it.name.lowercase() }
        templatesMutex.withLock { saveTemplates(templates) }
    }

    private fun readTemplates(): List<RedirectTemplate> {
        val content = AppPreferences.getString(KEY_REDIRECT_TEMPLATES)
        if (content == cachedContent) return cachedTemplates
        val templates = RedirectTemplate.listFromJson(content)
        cachedContent = content
        cachedTemplates = templates
        return templates
    }

    private fun saveTemplates(templates: List<RedirectTemplate>) {
        val root = JsonObject()
        val array = JsonArray()
        templates.forEach { array.add(it.toJson()) }
        root.addProperty("version", 1)
        root.add("templates", array)
        val content = gson.toJson(root)
        AppPreferences.put(KEY_REDIRECT_TEMPLATES, content)
        cachedContent = content
        cachedTemplates = templates
    }

    companion object {
        private val templatesMutex = Mutex()
        private var cachedContent: String? = null
        private var cachedTemplates: List<RedirectTemplate> = emptyList()
    }
}
