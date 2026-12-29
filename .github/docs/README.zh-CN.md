<div align="center">

# Storage Redirect X

[![English](https://img.shields.io/badge/English-red)](../../README.md)
[![简体中文](https://img.shields.io/badge/简体中文-blue)](README.zh-CN.md)

![Android](https://img.shields.io/badge/Android-12%2B-3DDC84?logo=android&logoColor=white)
![Root](https://img.shields.io/badge/Root-必需-critical)
![Zygisk](https://img.shields.io/badge/Zygisk-必需-orange)

Android Zygisk 模块 + Kotlin Compose 管理应用，用于重定向应用的共享存储访问。

</div>

Storage Redirect X 通过 Zygisk Hook 和挂载命名空间规则重定向应用对共享存储的访问，让应用写入私有沙盒或指定目录，减少公共目录中的杂乱文件。规则按 Android 用户和应用分别配置，并支持只读、不可访问和路径映射等例外。管理应用还提供云端规则建议、模板、文件监视、日志与备份还原能力。

## 快速导航

- [前置条件](#前置条件)
- [快速开始](#快速开始)
- [管理应用使用教程](#管理应用使用教程)
- [设置项说明](#设置项说明)
- [规则编写指南](#规则编写指南)
- [手动配置](#手动配置)
- [云端规则](#云端规则)
- [构建命令](#构建命令)
- [支持项目](#支持项目)

## 前置条件

> **重要**
> 使用前请先确认：
>
> - 设备运行 Android 12+ 且已 Root
> - 已在 Root 管理器中启用 Zygisk
> - 已安装 Storage Redirect X 模块 zip，并且设备已至少重启一次
> - 首次打开管理应用时已授予 Root 权限和通知权限

## 快速开始

1. 确认设备已 Root，且 Zygisk 已开启。
2. 在 Root 管理器中刷入 Storage Redirect X 模块 zip。
3. 重启设备。
4. 安装并打开管理应用 APK，授予 Root 权限与通知权限。
5. 在 `首页` 确认模块状态显示 `模块已激活`。
6. 进入 `应用`，切换到目标用户，选择目标应用，打开 `开启重定向`。
7. 按需在 `允许访问路径`、`只读路径`、`不可访问路径` 或 `路径映射` 中添加规则。
8. 重新打开目标应用。所有规则改动会即时保存，并自动停止目标应用进程，使其在下次启动时生效。

> **说明** 规则配置页没有单独的“保存”按钮：开关、路径和映射一经修改就会写入模块配置。

## 管理应用使用教程

底部导航栏包含四个页面：`首页`、`应用`、`监视`、`设置`。

### 首页

- **模块状态**：`模块已激活`、`模块已禁用`（在 Root 管理器中启用模块后重启）、`模块未运行`（模块守护进程未启动或异常退出）、`模块未安装`（刷入模块后重启）。
- **已重定向应用**与**生效次数**：查看已启用重定向的应用数量与重定向生效统计。
- **快捷操作**：
  - `规则模板`：管理可复用的路径规则。
  - `模块日志`：查看重定向与 Hook 记录。
  - `重启媒体工具`：重启 MediaProvider 让新规则立即生效；同时会关闭已开启重定向的应用，期间相册、相机可能短暂无法访问，点击前会弹出确认提示。模块未运行时不可用。
- **设备信息**：Android 版本、内核、SELinux 状态、设备型号与架构。

### 应用

- `切换用户`：选择要配置的 Android 用户（机主、第二用户、工作资料等）。
- `搜索应用…` 与 `筛选`：支持 `显示系统应用`、`已重定向优先`，以及 `按名称排序` / `按安装时间排序`。
- `已重定向`、`共享 UID` 标签分别标识已启用重定向的应用和共享 UID 的关联包。
- 点按应用进入规则配置页（见 [设置项说明](#设置项说明)）。
- 多选模式支持 `应用模板`（可选择 `合并` 或 `覆盖`，应用后会开启重定向开关）和 `还原规则`（移除已选应用的全部允许路径和路径映射，重定向开关保持不变）。
- 规则页顶栏支持 `选择模板` 与 `保存当前配置为模板`；保存模板要求当前应用至少有一条允许路径或路径映射。

### 监视、日志与模板

- `监视`：展示文件访问记录，支持搜索应用名、包名或路径，按操作与来源筛选、`加载更早记录` 和 `清空监视记录`。需先在设置中开启 `文件监视`，且应用访问共享存储后才会产生记录。
- `日志`：模块运行日志的关键字过滤、刷新、导出与清空。
- `模板`：新增、编辑、删除模板，并在应用规则页以 `合并` 或 `覆盖` 方式应用。

## 设置项说明

### 应用规则页设置

从 `应用` 页面选择用户和目标应用进入。此页所有改动即时生效，目标应用会被自动停止。

| 设置项 | 含义与用途 |
| --- | --- |
| `开启重定向` | 当前应用与用户的主开关。关闭后仍保留已保存的规则，方便再次开启。 |
| `沙盒` | 未命中规则的路径是否重定向到应用私有沙盒（`/storage/emulated/<userId>/Android/data/<包名>/sdcard`）。系统应用默认关闭，其他应用默认开启。关闭后仅执行已配置规则，未命中路径保持真实。 |
| `默认规则` | 仅在 `沙盒` 开启时显示。开启（默认）：未命中规则的路径全部进入应用私有沙盒；关闭：仅 `沙盒路径` 中的路径进入沙盒，其余路径保持真实。 |
| `沙盒路径` | 仅在 `沙盒` 开启且 `默认规则` 关闭时显示。填写需要重定向到沙盒的相对路径，不支持 `!`、`^`、`$` 前缀和通配符。 |
| `云端规则` 卡片 | 开启 `使用云端规则` 后显示当前应用的简短建议；未开启时显示 `开启` 按钮用于全局启用。详见 [云端规则](#云端规则)。 |
| `允许访问路径` | 允许应用直接访问的真实路径，对应 `allowed_real_paths`；同时管理 `!` 排除规则（列表中带 `排除` 标签）。 |
| `只读路径` | `^` 规则，同样保存于 `allowed_real_paths`：恢复真实目录并挂载为只读。 |
| `不可访问路径` | `$` 规则，同样保存于 `allowed_real_paths`：用空只读挂载覆盖，并在 MediaStore 中隐藏。 |
| `路径映射` | `请求路径 -> 最终路径` 改写。应用访问请求路径时，实际读写的是最终路径。 |
| `共享 UID` 卡片 | 列出与该应用共享 UID 的包；开关或配置任一应用都会同步影响所有关联应用。 |

每个路径行可点按编辑或删除；每个分区底部有对应的添加按钮，会打开目录选择器。路径映射通过 `添加映射` 填写 `请求路径` 与 `最终路径`，两个字段也都支持浏览选择目录。

### 设置页

| 分组 | 设置项 | 含义与用途 |
| --- | --- | --- |
| 外观 | `主题` | 进入主题页（见下文）。 |
| 外观 | `语言` | 跟随系统 / English / 简体中文；切换后重建界面生效。 |
| 云端规则 | `使用云端规则` | 全局开关，对所有应用和 Android 用户生效。 |
| 文件监视 | `文件监视` | 开启对 MediaProvider 和已启用重定向应用的文件操作监视，需要 Root。 |
| 文件监视 | `文件监视日志保存时间` | 监视记录保留时长：1 小时、6 小时、1 天、3 天、7 天（默认）、30 天、`保留至手动清空`。 |
| 工具 | `FuseFixer` | 在 MediaProvider FUSE 路径校验中清理隐藏 Unicode 标记，用于兼容性修复，需要 Root。 |
| 工具 | `日志` | 查看模块运行日志。 |
| 备份与还原 | `备份包名配置与模板` | 通过系统文件选择器将包名配置与模板导出为 ZIP，需要 Root。 |
| 备份与还原 | `还原包名配置与模板` | 通过系统文件选择器导入此前导出的 ZIP（或 JSON / 纯文本配置），需要 Root。 |
| 关于 | `关于` | 查看应用版本、项目主页与开源协议。 |
| 关于 | `检查更新` | 进入检查更新页。 |

### 主题页

| 设置项 | 含义与用途 |
| --- | --- |
| `主题` | 跟随系统 / 浅色 / 深色。 |
| `动态取色` | 启用系统动态取色（Material You）。 |
| `主题色` | 强调色，默认 `系统`，也可从内置颜色中选择。 |
| `配色风格` / `配色规范` | 调色风格与配色规范。 |
| `悬浮底栏` | 让底部导航栏悬浮覆盖在页面内容之上。 |
| `顶栏模糊` / `底栏模糊` | 为顶栏、底栏启用背景模糊与半透明效果。 |
| `预测性返回手势` | 启用预测性返回手势支持。 |
| `页面缩放` | 调整整体界面缩放比例。 |

### 检查更新页

| 设置项 | 含义与用途 |
| --- | --- |
| `启动时检查更新` | 应用启动时自动检查新版本。 |
| `更新通道` | 正式版 / 测试版。 |
| `立即检查` | 立即检查更新，发现新版本时可前往下载。 |

## 规则编写指南

### 路径格式与限制

- 所有路径均**相对于 `/storage/emulated/<userId>`**。用户 `0` 的 `Download/MyApp` 表示 `/storage/emulated/0/Download/MyApp`；用户 `10` 的同一规则表示 `/storage/emulated/10/Download/MyApp`。
- 不能以 `/` 开头，不能包含 `.` 或 `..` 路径段。
- `Android` 目录始终允许访问。管理应用界面中，只有在 `Android/media` 下才能设置 `!` 排除、`^` 只读或 `$` 不可访问，其他 `Android` 路径会被拒绝。
- 不要配置 `Android/data`、`Android/media`、`Android/obb` 等 Android 私有存储目录；管理应用会明确拒绝 `Android/data`。唯一例外是路径映射的 `请求路径` 可以使用本应用自身 `Android/data/<包名>/` 下除 `sdcard` 外的子目录。
- 管理应用界面中的路径不支持 `*` 或 `?` 通配符。手动编辑 JSON 时，`allowed_real_paths` 支持 `*` 和 `?` 通配符，`path_mappings` 与 `sandbox_paths` 不支持。
- `path_mappings` 只接受普通相对路径，不支持 `!`、`^`、`$`、`*`、`?`，且 `request_path` 与 `final_path` 不能相同。

### 规则类型与前缀

真实路径规则共用一个列表（`allowed_real_paths`），通过前缀区分类型：

| 前缀 | 界面分区 | 行为 |
| --- | --- | --- |
| 无前缀 | `允许访问路径` | 恢复真实目录，应用直接读写真实路径。 |
| `!` | `允许访问路径`（`排除` 标签） | 从更宽泛的允许/通配符规则中排除，重新走默认重定向。 |
| `^` | `只读路径` | 恢复真实目录并挂载为只读；读取看到真实内容，写入返回 `EROFS`。 |
| `$` | `不可访问路径` | 用空只读挂载覆盖，并隐藏匹配的 MediaStore 条目；打开、枚举与写入均失败，`stat` 仍可看到目录本身。 |

### 优先级

以用户 `0` 的应用 `com.example` 为例，`沙盒` 开启时的默认重定向根目录为：

```text
/storage/emulated/0/Android/data/com.example/sdcard
```

规则按以下顺序判定（命中即停止）：

| 优先级 | 规则 | 行为 |
| --- | --- | --- |
| 1 | `allowed_real_paths` 中的 `$` | 不可访问：读写失败，MediaStore 条目隐藏；优先于映射、排除与允许规则。 |
| 2 | `path_mappings` | 按 `request_path` 最长前缀匹配，改写到 `final_path`。 |
| 3 | `allowed_real_paths` 中的 `!` | 排除：重新走默认重定向目标。 |
| 4 | `sandbox_paths` | `沙盒` 开启且 `默认规则` 关闭时，命中路径进入应用私有沙盒（优先于允许规则）。 |
| 5 | `allowed_real_paths`（无前缀或 `^`） | 恢复同路径真实目录；带 `^` 时挂载为只读。 |
| 6 | 默认重定向 | `沙盒` 开启且（`默认规则` 开启或命中 `sandbox_paths`）时，移动到默认重定向根目录下。 |
| 7 | 保持原路径 | `沙盒` 关闭，或 `默认规则` 关闭且未命中 `sandbox_paths`。 |

### 在界面中逐步添加规则

1. 打开 `应用`，选择用户和目标应用，开启 `开启重定向`。
2. 先确定 `沙盒` 与 `默认规则`：
   - 保持 `默认规则` 开启：除例外的路径外全部重定向到沙盒（最常见用法）。
   - 关闭 `默认规则` 并添加 `沙盒路径`：只重定向指定目录。
   - 关闭 `沙盒`：仅执行显式配置的路径规则。
3. 添加真实路径规则：点按 `添加路径`（允许访问路径）、`添加只读路径` 或 `添加不可访问路径`：
   - 目录选择器可在 `内部存储` 与 `应用私有目录` 间切换，支持搜索当前目录、显示隐藏目录、名称升序/降序以及多选文件夹。
   - 点按选择器中的模式按钮，可在 `允许访问` / `排除目录` / `只读目录` / `不可访问目录` 之间切换，再点按确认按钮（`添加` / `排除` / `只读` / `不可访问`）。
   - 也可以点按已有规则行直接编辑路径文本，规则前缀保持不变，并从行内标签识别类型。
4. 添加映射：点按 `添加映射`，填写 `请求路径` 与 `最终路径`（也可分别点按浏览选择单个目录），两个路径不能相同。
5. 在 `监视` 或 `日志` 中核对结果，并重新打开目标应用。每次改动后目标应用都会被自动停止。

常见校验提示：路径不能为空、必须为相对路径（不能以 `/` 开头）、不能包含 `..`、不能位于 `Android/data` 下、`Android` 目录始终允许访问（仅 `Android/media` 可排除/只读/不可访问）、界面路径不支持 `*` 或 `?`、映射路径不支持 `!` 或 `^` 前缀、请求路径与最终路径不能相同。

### 常见示例

以下示例均假设用户为 `0`、应用为 `com.example`。

**示例 1：默认重定向，仅放行一个公共目录**

目标：所有共享存储写入进入 `/storage/emulated/0/Android/data/com.example/sdcard`，但 `Download/Shared` 保持真实路径。

- 界面：`沙盒` 开、`默认规则` 开，在 `允许访问路径` 添加 `Download/Shared`。
- JSON：

```json
{
  "users": {
    "0": {
      "enabled": true,
      "allowed_real_paths": ["Download/Shared"]
    }
  }
}
```

- `/storage/emulated/0/DCIM/MyApp/a.jpg` → `/storage/emulated/0/Android/data/com.example/sdcard/DCIM/MyApp/a.jpg`
- `/storage/emulated/0/Download/Shared/a.txt` → 保持不变

**示例 2：放行父目录并排除子目录**

目标：`Pictures` 保持真实路径，但 `Pictures/Private` 走默认重定向。

- 界面：在 `允许访问路径` 添加 `Pictures`，再用目录选择器的 `排除目录` 模式选择 `Pictures/Private`（在同分区显示为 `排除` 标签）。
- JSON：

```json
{
  "users": {
    "0": {
      "enabled": true,
      "allowed_real_paths": ["Pictures", "!Pictures/Private"]
    }
  }
}
```

- `/storage/emulated/0/Pictures/photo.jpg` → 保持不变
- `/storage/emulated/0/Pictures/Private/secret.jpg` → `/storage/emulated/0/Android/data/com.example/sdcard/Pictures/Private/secret.jpg`

**示例 3：只读参考目录与不可访问目录**

目标：允许读取 `Documents/Templates` 但禁止修改，并完全隐藏 `Download/Private`。

- 界面：在 `只读路径` 添加 `Documents/Templates`，在 `不可访问路径` 添加 `Download/Private`。
- JSON：

```json
{
  "users": {
    "0": {
      "enabled": true,
      "allowed_real_paths": ["^Documents/Templates", "$Download/Private"]
    }
  }
}
```

- `^Documents/Templates`：读取看到真实文件，写入返回 `EROFS`。
- `$Download/Private`：打开、枚举与写入均失败，MediaStore 中的对应条目被隐藏。

**示例 4：把请求路径改写到另一个最终路径**

目标：应用仍访问 `DCIM/MyApp`，但实际文件落在 `Pictures/MyApp`。

- 界面：`添加映射`，`请求路径` 填 `DCIM/MyApp`，`最终路径` 填 `Pictures/MyApp`。
- JSON：

```json
{
  "users": {
    "0": {
      "enabled": true,
      "path_mappings": {
        "DCIM/MyApp": "Pictures/MyApp"
      }
    }
  }
}
```

- `/storage/emulated/0/DCIM/MyApp/a.jpg` → `/storage/emulated/0/Pictures/MyApp/a.jpg`

**示例 5：只重定向指定目录到沙盒**

目标：所有路径保持真实，仅 `Download/Cache` 与 `Movies/Temp` 进入应用私有沙盒。

- 界面：`沙盒` 开、`默认规则` 关，在 `沙盒路径` 添加这两个目录。
- JSON：

```json
{
  "users": {
    "0": {
      "enabled": true,
      "sandbox_enabled": true,
      "sandbox_default_enabled": false,
      "sandbox_paths": ["Download/Cache", "Movies/Temp"]
    }
  }
}
```

### `allowed_real_paths` 与 `path_mappings` 同时配置时

1. 不冲突时，各管各的：`allowed_real_paths` 恢复真实目录，`path_mappings` 改写到另一个最终目录。
2. 父子目录同时出现时，子目录映射生效。例如允许 `DCIM`，同时映射 `DCIM/MyApp -> Pictures/MyApp`：其他 `DCIM` 内容走真实目录，`DCIM/MyApp` 走映射目标。
3. 同一路径同时被允许和映射时，映射优先。例如允许 `Download/Public`，同时映射 `Download/Public -> Documents/Public`，最终走 `Documents/Public`。

### 共享 UID 与多用户

- 共享 UID 的应用会同步重定向开关与规则配置。
- 每个 Android 用户拥有独立的 `users.<userId>` 配置块，其中的路径会拼接到对应用户的 `/storage/emulated/<userId>`。

## 手动配置

设备上的配置目录：

```text
/data/adb/modules/storage.redirect.x/config/
├─ global.json
└─ apps/
   └─ <包名>.json
```

### 全局配置 `global.json`

```json
{
  "file_monitor_enabled": true,
  "fuse_fixer_enabled": false,
  "file_monitor_retention_seconds": 604800
}
```

- `file_monitor_enabled`：开启对 MediaProvider 与已启用重定向应用的文件操作监视，对应 `文件监视` 开关。
- `fuse_fixer_enabled`：开启可选的 MediaProvider FUSE 路径兼容 Hook，对应 `FuseFixer` 开关。
- `file_monitor_retention_seconds`：文件监视日志保留秒数，对应 `文件监视日志保存时间`；默认 `604800`（7 天），`0` 表示保留至手动清空。

### 应用配置 `apps/<包名>.json`

```json
{
  "users": {
    "0": {
      "enabled": true,
      "sandbox_enabled": true,
      "sandbox_default_enabled": true,
      "sandbox_paths": ["Download/Cache"],
      "allowed_real_paths": [
        "Download/MyApp",
        "Documents/MyApp",
        "Pictures/*",
        "!Pictures/Private",
        "^Documents/ReadOnly",
        "$Download/Private"
      ],
      "path_mappings": {
        "DCIM/MyApp": "Pictures/MyApp"
      }
    }
  }
}
```

- `enabled`：该用户下重定向主开关；存在用户块时缺省为 `true`。
- `sandbox_enabled`：未命中规则的路径是否进入应用私有沙盒；不填写时系统应用默认关闭，其他应用默认开启。
- `sandbox_default_enabled`：沙盒开启时未命中规则的路径是否默认进入沙盒；缺省为 `true`。为 `false` 时仅 `sandbox_paths` 进入沙盒。
- `sandbox_paths`：沙盒开启且 `sandbox_default_enabled` 为 `false` 时重定向到沙盒的相对路径，不支持前缀与通配符。
- `allowed_real_paths`：可带 `!`、`^`、`$` 前缀的相对路径；手动 JSON 还支持 `*` 和 `?` 通配符。
- `path_mappings`：对象形式 `{"request_path": "final_path"}`，也兼容数组形式：

```json
{
  "path_mappings": [
    {
      "request_path": "DCIM/MyApp",
      "final_path": "Pictures/MyApp"
    }
  ]
}
```

### 最小样板与多用户样板

用户 `0` 的最小可用配置：

```json
{
  "users": {
    "0": {
      "enabled": true
    }
  }
}
```

机主（`0`）与工作资料（`10`）使用不同规则：

```json
{
  "users": {
    "0": {
      "enabled": true,
      "allowed_real_paths": ["Download/OwnerOnly"]
    },
    "10": {
      "enabled": true,
      "allowed_real_paths": ["Download/WorkProfile"],
      "path_mappings": {
        "Movies/Input": "Movies/WorkMapped"
      }
    }
  }
}
```

### 手动改配置后如何生效

- 模块服务运行时会监听 `config/apps` 下的手动 JSON 变更，生效配置变化后会自动停止受影响的应用，下次启动时应用新规则。
- 如果没有自动生效，可重启相关应用、使用 `首页` 的 `重启媒体工具`，或直接重启设备。

## 云端规则

`使用云端规则` 是管理器的全局开关（位于 `设置` 或云端规则卡片），对其管理的所有应用和 Android 用户生效。开启后，应用规则页的云端规则卡片会显示该应用的简短建议，打开 `开启重定向` 时会自动合并 [Kindness-Net/storage-redirection-x-rules](https://github.com/Kindness-Net/storage-redirection-x-rules) 中匹配的 SRX 原生规则。同路径以已有手动配置为准，共享 UID 应用保持同步；管理器使用离线缓存，缓存超过 24 小时后按需更新。云端暂时不可用时仍按本地配置开启。关闭云端规则只停止后续自动引入，不删除现有应用配置或文件。

## 构建命令

支持的 ABI：`arm64-v8a`、`x86_64`。首次构建前初始化底层库子模块：

```bash
git submodule update --init
git -C srx_core/third_party/lsplant submodule update --init --recursive -- lsplant/src/main/jni/external/dex_builder
```

CMake 会下载并校验固定版本的官方 libcxx 包，用于构建 LSPlant 标准库模块。常用构建命令：

```bash
PYTHONUTF8=1 python scripts/build.py build-zygisk --abi arm64-v8a
PYTHONUTF8=1 python scripts/build.py build-apk --abi arm64-v8a
PYTHONUTF8=1 python scripts/build.py build-all
```

常用参数：`--abi arm64-v8a|x86_64`、`--debug`、`--ndk <路径>`、`-v`。模块 zip 输出到 `build/zygisk/`，发布 APK 输出到 `build/apk/`。环境要求：Python 3.10+、可用的 JDK 与 `javac`、Android SDK（build-tools 的 `d8` 与 `android-37.0` 平台）、Android NDK `30.0.16248370`、CMake 3.28+、Ninja、Rust `>= 1.93.1`（含 Android 目标）。

## 支持项目

如果你喜欢我的工作，欢迎通过[爱发电](https://afdian.com/a/KiritoXD)支持项目维护，也欢迎在 GitHub 提交问题与贡献。谢谢你们！
