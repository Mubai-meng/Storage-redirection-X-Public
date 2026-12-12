package com.storage.redirect.x.ui.page

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.storage.redirect.x.R
import com.storage.redirect.x.data.model.PathValidationResult
import com.storage.redirect.x.data.model.RealPathRuleMode
import com.storage.redirect.x.data.model.StoragePathMapping
import com.storage.redirect.x.ui.component.PAGE_GROUP_GAP
import com.storage.redirect.x.ui.component.STATUS_DENIED_COLOR
import com.storage.redirect.x.ui.component.STATUS_READONLY_COLOR
import com.storage.redirect.x.ui.component.StatusTag
import com.storage.redirect.x.ui.icon.AppIcons
import top.yukonga.miuix.kmp.basic.Card
import top.yukonga.miuix.kmp.basic.CardDefaults
import top.yukonga.miuix.kmp.basic.HorizontalDivider
import top.yukonga.miuix.kmp.basic.Icon
import com.storage.redirect.x.ui.component.SrxIconButton as IconButton
import top.yukonga.miuix.kmp.basic.SmallTitle
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.squircle.squircleClip

// 规则配置页与模板编辑页共用：区块标题 + 规则卡片 + 卡片底部操作行
private val RULE_CARD_CONTENT_PADDING = 16.dp
private val RULE_CARD_ACTION_ROW_HEIGHT = 60.dp

// 区块标题
@Composable
internal fun RuleSectionTitle(title: String) {
    Spacer(Modifier.height(PAGE_GROUP_GAP))
    SmallTitle(
        text = title,
        insideMargin = PaddingValues(horizontal = RULE_CARD_CONTENT_PADDING, vertical = 8.dp),
    )
}

// 排除、只读与不可访问规则去掉前缀，分别用红色、黄色与深红色标签标出
@Composable
internal fun AllowedPathRow(
    path: String,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
    onEdit: (() -> Unit)? = null,
) {
    val mode = RealPathRuleMode.of(path)
    RuleRow(onEdit = onEdit, onDelete = onDelete, modifier = modifier) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = path.trim().removePrefix(mode.prefix),
                modifier = Modifier.weight(1f, fill = false),
                fontFamily = FontFamily.Monospace,
                fontSize = 14.sp,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            when (mode) {
                RealPathRuleMode.Exclude -> StatusTag(
                    label = stringResource(R.string.rule_config_tag_excluded),
                    color = MiuixTheme.colorScheme.error,
                    modifier = Modifier.padding(start = 6.dp),
                )
                RealPathRuleMode.ReadOnly -> StatusTag(
                    label = stringResource(R.string.rule_config_tag_readonly),
                    color = STATUS_READONLY_COLOR,
                    modifier = Modifier.padding(start = 6.dp),
                )
                RealPathRuleMode.Denied -> StatusTag(
                    label = stringResource(R.string.rule_config_tag_denied),
                    color = STATUS_DENIED_COLOR,
                    modifier = Modifier.padding(start = 6.dp),
                )
                RealPathRuleMode.Allow -> Unit
            }
        }
    }
}

@Composable
internal fun PathMappingRow(
    requestPath: String,
    finalPath: String,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
    onEdit: (() -> Unit)? = null,
) {
    RuleRow(onEdit = onEdit, onDelete = onDelete, modifier = modifier) {
        Text(
            text = requestPath,
            fontFamily = FontFamily.Monospace,
            fontSize = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            text = "→ $finalPath",
            modifier = Modifier.padding(top = 2.dp),
            fontFamily = FontFamily.Monospace,
            fontSize = 12.sp,
            color = MiuixTheme.colorScheme.onSurfaceVariantSummary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

// 卡片内的规则行：点按编辑，右侧删除
@Composable
private fun RuleRow(
    onEdit: (() -> Unit)?,
    onDelete: () -> Unit,
    modifier: Modifier,
    content: @Composable () -> Unit,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 2.dp)
            .clip(RoundedCornerShape(12.dp))
            .clickable(enabled = onEdit != null, onClick = { onEdit?.invoke() })
            .padding(start = RULE_CARD_CONTENT_PADDING, end = 4.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f).padding(vertical = 8.dp)) {
            content()
        }
        IconButton(onClick = onDelete) {
            Icon(
                AppIcons.Delete,
                contentDescription = stringResource(R.string.common_delete),
                modifier = Modifier.size(20.dp),
                tint = MiuixTheme.colorScheme.onSurfaceVariantSummary,
            )
        }
    }
}

@Composable
internal fun RuleEmptyRow(text: String) {
    Text(
        text = text,
        modifier = Modifier.fillMaxWidth().padding(24.dp),
        color = MiuixTheme.colorScheme.onSurfaceVariantSummary,
        textAlign = TextAlign.Center,
    )
}

// 卡片底部的操作行，顶部以分隔线与内容隔开
@Composable
internal fun CardActionRow(content: @Composable RowScope.() -> Unit) {
    HorizontalDivider(color = MiuixTheme.colorScheme.dividerLine)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(RULE_CARD_ACTION_ROW_HEIGHT)
            .padding(8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

@Composable
internal fun RowScope.CardActionButton(
    icon: ImageVector,
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val primary = MiuixTheme.colorScheme.primary
    Row(
        modifier = modifier
            .weight(1f)
            .fillMaxHeight()
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, modifier = Modifier.size(18.dp), tint = primary)
        Text(
            text = text,
            modifier = Modifier.padding(start = 6.dp),
            color = primary,
            fontSize = 15.sp,
            fontWeight = FontWeight.Medium,
        )
    }
}

// 规则分区：标题 + 卡片 + 固定底部添加入口，三类真实路径规则共用
internal fun LazyListScope.rulePathSection(
    titleResId: Int,
    count: Int,
    paths: List<IndexedValue<String>>,
    emptyTextResId: Int,
    addTextResId: Int,
    addTestTag: String,
    itemTagPrefix: String? = null,
    onAdd: () -> Unit,
    onEdit: ((Int) -> Unit)? = null,
    onDelete: (Int) -> Unit,
) {
    item(key = "$addTestTag/title", contentType = "rule_title") {
        RuleSectionTitle(
            title = stringResource(
                R.string.rule_config_section_count,
                stringResource(titleResId),
                count,
            ),
        )
    }
    if (paths.isEmpty()) {
        item(key = "$addTestTag/empty", contentType = "rule_empty") {
            RuleCardSlice(isFirst = true) {
                RuleEmptyRow(stringResource(emptyTextResId))
            }
        }
    }
    itemsIndexed(paths, key = { _, path -> "$addTestTag/path/${path.index}" }, contentType = { _, _ -> "rule_path" }) { rowIndex, (index, path) ->
        RuleCardSlice(isFirst = rowIndex == 0) {
            AllowedPathRow(
                path = path,
                onDelete = { onDelete(index) },
                onEdit = onEdit?.let { edit -> { edit(index) } },
                modifier = if (itemTagPrefix == null) Modifier
                else Modifier.testTag("${itemTagPrefix}_$index"),
            )
        }
    }
    item(key = "$addTestTag/action", contentType = "rule_action") {
        RuleCardSlice(isLast = true) {
            CardActionRow {
                CardActionButton(
                    icon = AppIcons.Add,
                    text = stringResource(addTextResId),
                    onClick = onAdd,
                    modifier = Modifier.testTag(addTestTag),
                )
            }
        }
    }
}

internal fun LazyListScope.ruleMappingSection(
    mappings: List<StoragePathMapping>,
    addTestTag: String,
    itemTagPrefix: String? = null,
    onAdd: () -> Unit,
    onEdit: (Int) -> Unit,
    onDelete: (Int) -> Unit,
) {
    item(key = "$addTestTag/title", contentType = "rule_title") {
        RuleSectionTitle(
            title = stringResource(
                R.string.rule_config_section_count,
                stringResource(R.string.rule_config_path_mappings),
                mappings.size,
            ),
        )
    }
    if (mappings.isEmpty()) {
        item(key = "$addTestTag/empty", contentType = "rule_empty") {
            RuleCardSlice(isFirst = true) {
                RuleEmptyRow(stringResource(R.string.rule_config_no_mappings))
            }
        }
    }
    itemsIndexed(mappings, key = { index, _ -> "$addTestTag/mapping/$index" }, contentType = { _, _ -> "rule_mapping" }) { index, mapping ->
        RuleCardSlice(isFirst = index == 0) {
            PathMappingRow(
                requestPath = mapping.requestPath,
                finalPath = mapping.finalPath,
                onEdit = { onEdit(index) },
                onDelete = { onDelete(index) },
                modifier = if (itemTagPrefix == null) Modifier
                else Modifier.testTag("${itemTagPrefix}_$index"),
            )
        }
    }
    item(key = "$addTestTag/action", contentType = "rule_action") {
        RuleCardSlice(isLast = true) {
            CardActionRow {
                CardActionButton(
                    icon = AppIcons.Add,
                    text = stringResource(R.string.rule_config_add_mapping),
                    onClick = onAdd,
                    modifier = Modifier.testTag(addTestTag),
                )
            }
        }
    }
}

@Composable
private fun RuleCardSlice(
    isFirst: Boolean = false,
    isLast: Boolean = false,
    content: @Composable ColumnScope.() -> Unit,
) {
    val modifier = Modifier.fillMaxWidth()
    Card(
        modifier = if (isFirst || isLast) modifier.squircleClip(
            topStart = if (isFirst) CardDefaults.CornerRadius else 0.dp,
            topEnd = if (isFirst) CardDefaults.CornerRadius else 0.dp,
            bottomEnd = if (isLast) CardDefaults.CornerRadius else 0.dp,
            bottomStart = if (isLast) CardDefaults.CornerRadius else 0.dp,
        ) else modifier,
        cornerRadius = 0.dp,
        content = content,
    )
}

internal fun resolvePathValidationErrorResId(result: PathValidationResult): Int {
    return when (result) {
        PathValidationResult.Empty -> R.string.rule_config_error_empty
        PathValidationResult.Absolute -> R.string.rule_config_error_absolute
        PathValidationResult.Traversal -> R.string.rule_config_error_traversal
        PathValidationResult.AndroidDataPath -> R.string.rule_config_error_android_prefix
        PathValidationResult.AndroidAlwaysAllowed -> R.string.rule_config_error_android_always_allowed
        PathValidationResult.WildcardNotAllowed -> R.string.rule_config_error_wildcard
        PathValidationResult.ExclusionNotAllowed -> R.string.rule_config_error_mapping_exclusion
        is PathValidationResult.Valid -> R.string.rule_config_error_empty
    }
}
