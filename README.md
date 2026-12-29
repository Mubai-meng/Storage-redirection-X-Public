<div align="center">

# Storage Redirect X

[![English](https://img.shields.io/badge/English-red)](README.md)
[![简体中文](https://img.shields.io/badge/简体中文-blue)](.github/docs/README.zh-CN.md)

![Android](https://img.shields.io/badge/Android-12%2B-3DDC84?logo=android&logoColor=white)
![Root](https://img.shields.io/badge/Root-Required-critical)
![Zygisk](https://img.shields.io/badge/Zygisk-Required-orange)

Android Zygisk module + Kotlin Compose manager app for redirecting app access to shared storage.

</div>

Storage Redirect X redirects app shared-storage operations through Zygisk hooks and mount namespace rules, so apps write to a private sandbox or a designated directory instead of cluttering public folders. Rules are configured per Android user and per app, with optional read-only, inaccessible, and path-mapping exceptions. Cloud rule suggestions, templates, file monitoring, logs, and backup/restore are provided by the manager app.

## Quick Navigation

- [Prerequisites](#prerequisites)
- [Quick Start](#quick-start)
- [Using the Manager App](#using-the-manager-app)
- [Settings Reference](#settings-reference)
- [Writing Rules](#writing-rules)
- [Manual Configuration](#manual-configuration)
- [Cloud Rules](#cloud-rules)
- [Build](#build)
- [Support](#support)

## Prerequisites

> **IMPORTANT**
> Before using this project, make sure:
>
> - Your device runs Android 12+ and is rooted.
> - Zygisk is enabled in your root manager.
> - The Storage Redirect X module zip is installed and the device has been rebooted at least once.
> - Root access (and notification permission) is granted to the manager app on first launch.

## Quick Start

1. Ensure your device is rooted and Zygisk is enabled.
2. Install the Storage Redirect X module zip in your root manager.
3. Reboot the device.
4. Install and open the manager APK; grant Root access and notification permission.
5. On **Home**, confirm the module status says **Module Active**.
6. Open **Apps**, switch to the target Android user, select the target app, and turn on **Enable Redirect**.
7. Add paths in **Allowed Paths**, **Read-only Paths**, **Inaccessible Paths**, or **Path Mappings** as needed.
8. Launch the target app again. Every rule change is saved immediately and stops the target app process so the new rules apply on next launch.

> **NOTE** There is no separate Save button in the rule editor: switches, paths, and mappings are written to the module config as soon as you change them.

## Using the Manager App

The bottom navigation bar has four tabs: **Home**, **Apps**, **Monitor**, and **Settings**.

### Home

- **Module status**: `Module Active`, `Module Disabled` (enable the module in your root manager and reboot), `Module Not Running` (daemon failed to start or crashed), or `Module Not Installed` (flash the module and reboot).
- **Redirected Apps** and **Redirect Count**: overview of enabled apps and redirect activity.
- **Quick actions**:
  - **Rule templates**: manage reusable rule sets.
  - **Module logs**: view redirect and hook records.
  - **Restart media tool**: restarts MediaProvider so new rules take effect right away. This also closes apps with redirection enabled; gallery and camera may be briefly unavailable, and a confirmation dialog is shown first. Unavailable when the module is not running.
- **Device info**: Android version, kernel, SELinux status, device model, and architecture.

### Apps

- **Switch User**: choose the Android user to configure (owner, secondary user, work profile, etc.).
- **Search apps** and **Filter**: show system apps, put redirected apps first, and sort by name or install time.
- **REDIRECTED** and **SHARED UID** tags mark apps that are enabled or share a UID with other packages.
- Tap an app to open its rule configuration page (see [Settings Reference](#settings-reference)).
- Multi-select mode supports **Apply template** (merge or replace, enabling the redirect switch) and **Restore rules** (removes all allowed and mapped paths while keeping the redirect switch unchanged).
- Top-bar actions on the rule page (or the app list) let you **Choose template** or **Save current config as template**; a template requires at least one allowed path or path mapping.

### Monitor, Logs and Templates

- **Monitor**: shows file access records (app/package/path search, operation and writer filters, **Load older records**, and **Clear monitor records**). Records appear only after **File monitoring** is enabled in Settings and apps access shared storage.
- **Logs**: keyword filter, refresh, export, and clear for the module running log.
- **Templates**: add, edit, and delete templates; apply a saved template to an app in **Merge** or **Replace** mode.

## Settings Reference

### App rule settings

Opened from **Apps** → select a user and app. All changes here take effect immediately; the target app is stopped automatically.

| Setting | Meaning and use |
| --- | --- |
| **Enable Redirect** | Master switch for this app and user. Disabling keeps the saved rules so you can turn it back on later. |
| **Sandbox** | Whether unmatched shared-storage paths are redirected to the app's private sandbox (`/storage/emulated/<userId>/Android/data/<package>/sdcard`). Defaults to off for system apps and on for other apps. When off, only rules you configure are applied and unmatched paths stay real. |
| **Default rule** | Shown when **Sandbox** is on. On (default): all unmatched paths go to the sandbox. Off: only paths listed in **Sandbox paths** go to the sandbox; everything else stays real. |
| **Sandbox paths** | Shown when **Sandbox** is on and **Default rule** is off. Relative paths (without `!`, `^`, `$`, or wildcards) that will be redirected to the sandbox. |
| **Cloud rules** card | Shows a recommendation for the selected app when **Use cloud rules** is enabled, or an **Enable** button to turn it on globally. See [Cloud Rules](#cloud-rules). |
| **Allowed Paths** | Real paths the app may access directly, stored in `allowed_real_paths`. Also manages `!` exclusion rules (shown with an **Excluded** tag). |
| **Read-only Paths** | `^` rules stored in `allowed_real_paths`: the real directory is restored and mounted read-only. |
| **Inaccessible Paths** | `$` rules stored in `allowed_real_paths`: the path is covered by an empty read-only mount and hidden from MediaStore. |
| **Path Mappings** | `request_path` → `final_path` rewrites. When the app accesses the request path, it actually reads and writes the final path. |
| **Shared UID** card | Lists packages sharing the app's UID. Switching or configuring any of them synchronizes the others. |

Each path row can be tapped to edit and has a delete button; each section has an **Add** button that opens the directory browser. Mapping rows have **Add Mapping** with **Request Path** and **Final Path** fields, and both fields also support directory selection.

### Settings page

| Group | Setting | Meaning and use |
| --- | --- | --- |
| Appearance | **Theme** | Opens the theme page (see below). |
| Appearance | **Language** | Follow System, English, or 简体中文; recreates the activity to apply. |
| Cloud rules | **Use cloud rules** | Global preference shared by all apps and Android users. |
| File monitor | **File monitoring** | Enables file operation monitoring for MediaProvider and redirected apps. Requires Root. |
| File monitor | **File monitor retention** | How long monitor records are kept: 1 hour, 6 hours, 1 day, 3 days, 7 days (default), 30 days, or **Keep until cleared**. |
| Tools | **FuseFixer** | Normalizes hidden Unicode marks in MediaProvider FUSE path checks for compatibility. Requires Root. |
| Tools | **Logs** | Opens the module running log. |
| Backup & Restore | **Backup package configs and templates** | Exports package configs and templates as a ZIP via the system file picker. Requires Root. |
| Backup & Restore | **Restore package configs and templates** | Imports a previously exported ZIP (or JSON/plain-text config) via the system file picker. Requires Root. |
| About | **About** | App version, project repository, and open source licenses. |
| About | **Check for Updates** | Opens the update page. |

### Theme page

| Setting | Meaning and use |
| --- | --- |
| **Theme mode** | Follow System, Light, or Dark. |
| **Dynamic color** | Use system dynamic color (Material You). |
| **Theme color** | Accent color; defaults to System, or pick one of the provided colors. |
| **Color style** / **Color spec** | Color palette style and specification. |
| **Floating bottom bar** | Overlay the bottom navigation bar on page content. |
| **Top bar blur** / **Bottom bar blur** | Blur and translucency for the top and bottom bars. |
| **Predictive back gesture** | Enable predictive back animation support. |
| **Page scale** | Adjust overall UI scale. |

### Update page

| Setting | Meaning and use |
| --- | --- |
| **Check on launch** | Automatically check for updates when the app starts. |
| **Update channel** | Stable or Test. |
| **Check now** | Run an update check immediately and show a download option if a newer version is found. |

## Writing Rules

### Path format and restrictions

- All paths are **relative to `/storage/emulated/<userId>`**. For user `0`, `Download/MyApp` means `/storage/emulated/0/Download/MyApp`; for user `10`, the same rule means `/storage/emulated/10/Download/MyApp`.
- Do not start a path with `/`, and do not use `.` or `..` segments.
- The `Android` directory is always accessible. In the manager UI, `!` exclusions, `^` read-only rules, and `$` inaccessible rules are only accepted under `Android/media`; attempts under other `Android` paths are rejected.
- Do not configure Android private storage such as `Android/data`, `Android/media`, or `Android/obb`. The manager explicitly rejects `Android/data`. As one exception, a mapping's **Request Path** may use a subdirectory inside this app's own `Android/data/<package>/` folder other than `sdcard`.
- In the manager UI, paths do not support `*`/`?` wildcards. In manual JSON configuration, `allowed_real_paths` supports `*` and `?` wildcards; `path_mappings` and `sandbox_paths` do not.
- `path_mappings` accepts only plain relative paths: `!`, `^`, `$`, `*`, and `?` are not supported, and `request_path` and `final_path` cannot be identical.

### Rule types and prefixes

Real-path rules share one list (`allowed_real_paths`) and are distinguished by a prefix:

| Prefix | UI section | Behavior |
| --- | --- | --- |
| none | **Allowed Paths** | Restore the real directory so the app reads and writes the real path. |
| `!` | **Allowed Paths** (**Excluded** tag) | Exclude from a broader allowed/wildcard rule; fall back to the default redirect. |
| `^` | **Read-only Paths** | Restore the real directory and mount it read-only; reads see real content, writes fail with `EROFS`. |
| `$` | **Inaccessible Paths** | Cover the path with an empty read-only mount and hide matching MediaStore rows; opening, listing, and writing fail while `stat` still reports the directory itself. |

### Priority order

With app `com.example` on user `0`, the default redirect base when **Sandbox** is on is:

```text
/storage/emulated/0/Android/data/com.example/sdcard
```

Rules are evaluated in this order (first match wins):

| Priority | Rule | Behavior |
| --- | --- | --- |
| 1 | `allowed_real_paths` with `$` | Inaccessible: reads and writes fail, MediaStore rows hidden. Takes precedence over mappings, exclusions, and allowed rules. |
| 2 | `path_mappings` | Longest matching `request_path` prefix rewrites to `final_path`. |
| 3 | `allowed_real_paths` with `!` | Excluded: go back to the default redirect target. |
| 4 | `sandbox_paths` | When **Sandbox** is on and **Default rule** is off, matched paths go to the app sandbox (ahead of allowed rules). |
| 5 | `allowed_real_paths` (plain or `^`) | Restore the real path; with `^`, mount it read-only. |
| 6 | Fallback redirect | When **Sandbox** is on and either **Default rule** is on or `sandbox_paths` matched, move the path under the default redirect base. |
| 7 | Keep original path | When **Sandbox** is off, or **Default rule** is off and `sandbox_paths` did not match. |

### Step-by-step: adding rules in the UI

1. Open **Apps**, select the user and app, and turn on **Enable Redirect**.
2. Configure **Sandbox** / **Default rule** first:
   - Keep **Default rule** on to redirect everything except your exceptions (typical usage).
   - Turn **Default rule** off and add **Sandbox paths** to redirect only selected folders.
   - Turn **Sandbox** off to apply only explicit path rules.
3. To add a real-path rule, tap **Add Path** (Allowed Paths), **Add Read-only Path**, or **Add Inaccessible Path**:
   - The directory browser opens on **Internal storage** or **App private storage**. You can search the current folder, show hidden folders, sort by name, and multi-select folders.
   - Tap the mode button in the browser to cycle between **Allow access**, **Exclude folders**, **Read-only folders**, and **Inaccessible folders**, then tap the confirm button (Add / Exclude / Read-only / Inaccessible).
   - Alternatively, tap an existing rule row to edit its path text; the prefix is preserved, and the row's tag identifies its mode.
4. To add a mapping, tap **Add Mapping**, enter **Request Path** and **Final Path** as relative paths (or use the browser to pick a single directory for each), and confirm. The two paths must differ.
5. Verify in **Monitor** or **Logs**, then relaunch the target app. The app is stopped automatically after each change.

Common validation messages: path cannot be empty, must be relative (no leading `/`), cannot contain `..`, cannot be under `Android/data`, the `Android` folder is always accessible (only `Android/media` can be excluded/read-only/inaccessible), wildcards are not supported in the UI, mapping paths do not support `!` or `^` prefixes, and request/final paths must differ.

### Common examples

All examples assume user `0` and app `com.example`.

**1. Default redirect with one shared folder allowed**

Goal: redirect all shared-storage writes to `/storage/emulated/0/Android/data/com.example/sdcard`, except `Download/Shared` which should stay in real shared storage.

- UI: **Sandbox** on, **Default rule** on, add `Download/Shared` under **Allowed Paths**.
- JSON:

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
- `/storage/emulated/0/Download/Shared/a.txt` → unchanged

**2. Allow a parent folder, exclude one child**

Goal: keep `Pictures` real except `Pictures/Private`, which should be redirected to the sandbox.

- UI: add `Pictures` in **Allowed Paths**, then use the browser's **Exclude folders** mode for `Pictures/Private` (displayed as an **Excluded** tag in the same section).
- JSON:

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

- `/storage/emulated/0/Pictures/photo.jpg` → unchanged
- `/storage/emulated/0/Pictures/Private/secret.jpg` → `/storage/emulated/0/Android/data/com.example/sdcard/Pictures/Private/secret.jpg`

**3. Read-only reference folder and inaccessible folder**

Goal: let the app read `Documents/Templates` but not modify it, and hide `Download/Private` completely.

- UI: add `Documents/Templates` under **Read-only Paths**, add `Download/Private` under **Inaccessible Paths**.
- JSON:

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

- `^Documents/Templates`: reads see real files, writes fail with `EROFS`.
- `$Download/Private`: open/list/write fail; matching MediaStore rows are hidden.

**4. Rewrite a request path to another final path**

Goal: the app still calls `DCIM/MyApp`, but files actually land in `Pictures/MyApp`.

- UI: **Add Mapping** with **Request Path** `DCIM/MyApp` and **Final Path** `Pictures/MyApp`.
- JSON:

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

**5. Redirect only selected folders (custom sandbox paths)**

Goal: leave all paths real except `Download/Cache` and `Movies/Temp`, which go to the app sandbox.

- UI: **Sandbox** on, **Default rule** off, add the two folders under **Sandbox paths**.
- JSON:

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

### When `allowed_real_paths` and `path_mappings` are both set

1. No overlap: each rule does its own job.
2. Parent + child overlap: the child mapping still applies. For example, allow `DCIM` and map `DCIM/MyApp -> Pictures/MyApp`; other files under `DCIM` stay real, while `DCIM/MyApp` follows the mapping.
3. Exact same path in both: the mapping wins. For example, allow `Download/Public` and map `Download/Public -> Documents/Public`; the final path is `Documents/Public`.

### Shared UID and multi-user configuration

- Apps sharing a UID synchronize their redirect switch and rule configuration.
- Each Android user has an independent `users.<userId>` block. Paths in each block are resolved against that user's `/storage/emulated/<userId>`.

## Manual Configuration

The config directory on the device is:

```text
/data/adb/modules/storage.redirect.x/config/
├─ global.json
└─ apps/
   └─ <package_name>.json
```

### `global.json`

```json
{
  "file_monitor_enabled": true,
  "fuse_fixer_enabled": false,
  "file_monitor_retention_seconds": 604800
}
```

- `file_monitor_enabled`: enable file operation monitoring for MediaProvider and redirected apps (matches the **File monitoring** switch).
- `fuse_fixer_enabled`: enable the optional MediaProvider FUSE path compatibility hook (matches the **FuseFixer** switch).
- `file_monitor_retention_seconds`: monitor log retention in seconds; matches **File monitor retention**. `604800` (7 days) is the default; `0` means keep until cleared manually.

### `apps/<package>.json`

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

- `enabled`: redirect master switch for this user; defaults to `true` when the user block exists.
- `sandbox_enabled`: whether unmatched paths redirect to the app sandbox; omitted means off for system apps and on for other apps.
- `sandbox_default_enabled`: when the sandbox is on, whether unmatched paths redirect to the sandbox; defaults to `true`. When `false`, only `sandbox_paths` are redirected.
- `sandbox_paths`: relative paths redirected to the sandbox when `sandbox_default_enabled` is `false`; no prefixes or wildcards.
- `allowed_real_paths`: relative paths with optional `!`, `^`, `$` prefixes; manual JSON also supports `*` and `?` wildcards.
- `path_mappings`: object form `{"request_path": "final_path"}`. The array compatibility form is also accepted:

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

### Minimal and multi-user samples

Minimal config for user `0`:

```json
{
  "users": {
    "0": {
      "enabled": true
    }
  }
}
```

Different rules for the owner (`0`) and a work profile (`10`):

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

### Applying manual changes

- While the module service is running, changes under `config/apps` are watched; effective changes automatically stop the affected packages so the new rules apply on next launch.
- If changes do not apply, restart the affected apps, use **Restart media tool** on **Home**, or reboot the device.

## Cloud Rules

**Use cloud rules** is a global manager preference (in **Settings** or from a cloud-rule card), shared across all apps and Android users. When enabled, the card on each app's rule page shows a short recommendation, and turning on **Enable Redirect** automatically merges matching native SRX rules from [Kindness-Net/storage-redirection-x-rules](https://github.com/Kindness-Net/storage-redirection-x-rules). Existing manual settings take precedence, shared UID packages stay synchronized, and the offline catalog cache is refreshed on demand when older than 24 hours. If the catalog is unavailable, local settings still apply. Turning it off only stops future automatic imports; existing configs and files are kept.

## Build

Supported ABIs: `arm64-v8a` and `x86_64`. Initialize submodules before the first build:

```bash
git submodule update --init
git -C srx_core/third_party/lsplant submodule update --init --recursive -- lsplant/src/main/jni/external/dex_builder
```

CMake downloads and verifies a pinned official libcxx package for LSPlant. Build commands:

```bash
PYTHONUTF8=1 python scripts/build.py build-zygisk --abi arm64-v8a
PYTHONUTF8=1 python scripts/build.py build-apk --abi arm64-v8a
PYTHONUTF8=1 python scripts/build.py build-all
```

Useful options: `--abi arm64-v8a|x86_64`, `--debug`, `--ndk <path>`, `-v`. Module zips go to `build/zygisk/`; release APKs go to `build/apk/`. Requirements: Python 3.10+, JDK with `javac`, Android SDK build-tools (`d8`) and platform `android-37.0`, Android NDK `30.0.16248370`, CMake 3.28+, Ninja, and Rust `>= 1.93.1` with Android targets.

## Support

If you like this project, consider supporting ongoing maintenance through [Afdian](https://afdian.com/a/KiritoXD). Contributions and issue reports are welcome on GitHub.
