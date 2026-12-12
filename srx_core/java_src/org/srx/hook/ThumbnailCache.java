package org.srx.hook;

import android.content.Context;
import android.net.Uri;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructStat;
import android.util.Log;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.regex.Pattern;

final class ThumbnailCache {
  private static final int MAX_FILES = 128;
  private static final long MAX_BYTES = 32L * 1024 * 1024;
  private static final Pattern CACHE_NAME = Pattern.compile("[0-9a-f]{64}\\.jpg");
  private static final AtomicBoolean IS_TRIMMING = new AtomicBoolean();
  private static final AtomicBoolean IS_TRIM_PENDING = new AtomicBoolean();

  private static final class CacheFile {
    final File file;
    final long bytes;
    final long modified;

    CacheFile(File file, StructStat stat) {
      this.file = file;
      bytes = stat.st_size;
      modified = stat.st_mtim.tv_sec * 1000 + stat.st_mtim.tv_nsec / 1000000;
    }
  }

  private ThumbnailCache() {}

  static File fileFor(Context context, int uid, Uri uri, File source) throws IOException {
    StructStat stat;
    try {
      stat = Os.stat(source.getAbsolutePath());
    } catch (ErrnoException error) {
      throw new IOException("Cannot stat redirected media: " + source, error);
    }
    // 每次请求核对目标文件版本，配置切换和同路径替换不得复用旧内容。
    String key = uid + "\n" + uri + "\n" + source.getAbsolutePath() + "\n"
        + stat.st_dev + ":" + stat.st_ino + ":" + stat.st_size + ":"
        + stat.st_mtim.tv_sec + ":" + stat.st_mtim.tv_nsec + ":"
        + stat.st_ctim.tv_sec + ":" + stat.st_ctim.tv_nsec;
    File directory = new File(context.getCacheDir(), "srx-thumbnails-v1");
    if (!directory.isDirectory() && !directory.mkdirs() && !directory.isDirectory())
      throw new IOException("Cannot create thumbnail cache: " + directory);
    return new File(directory, digest(key) + ".jpg");
  }

  private static String digest(String key) {
    byte[] bytes;
    try {
      bytes = MessageDigest.getInstance("SHA-256").digest(key.getBytes(StandardCharsets.UTF_8));
    } catch (NoSuchAlgorithmException error) {
      throw new IllegalStateException("SHA-256 unavailable", error);
    }
    char[] hex = "0123456789abcdef".toCharArray();
    char[] result = new char[bytes.length * 2];
    for (int i = 0; i < bytes.length; i++) {
      result[i * 2] = hex[(bytes[i] & 255) >>> 4];
      result[i * 2 + 1] = hex[bytes[i] & 15];
    }
    return new String(result);
  }

  static void trim(File directory) {
    IS_TRIM_PENDING.set(true);
    if (!IS_TRIMMING.compareAndSet(false, true))
      return;
    try {
      do {
        IS_TRIM_PENDING.set(false);
        trimDirectory(directory);
      } while (IS_TRIM_PENDING.get());
    } finally {
      IS_TRIMMING.set(false);
      if (IS_TRIM_PENDING.get())
        trim(directory);
    }
  }

  private static void trimDirectory(File directory) {
    File[] files = directory.listFiles(file -> CACHE_NAME.matcher(file.getName()).matches());
    if (files == null) {
      Log.w("SRX", "thumbnail cache listing failed path=" + directory);
      return;
    }
    long bytes = 0;
    CacheFile[] entries = new CacheFile[files.length];
    int entryCount = 0;
    for (File file : files) {
      StructStat stat;
      try {
        stat = Os.stat(file.getAbsolutePath());
      } catch (ErrnoException error) {
        if (error.errno == OsConstants.ENOENT)
          continue;
        Log.w("SRX", "thumbnail cache stat failed path=" + file, error);
        return;
      }
      entries[entryCount++] = new CacheFile(file, stat);
      bytes += stat.st_size;
    }
    if (entryCount <= MAX_FILES && bytes <= MAX_BYTES)
      return;
    Arrays.sort(entries, 0, entryCount,
        (left, right) -> Long.compare(left.modified, right.modified));
    int count = entryCount;
    // 只清理自有缓存；已经返回的文件描述符仍持有对应内容。
    for (int i = 0; i < entryCount; i++) {
      if (count <= MAX_FILES && bytes <= MAX_BYTES)
        break;
      CacheFile entry = entries[i];
      if (entry.file.delete()) {
        count--;
        bytes -= entry.bytes;
      } else if (entry.file.exists()) {
        Log.w("SRX", "thumbnail cache eviction failed path=" + entry.file);
      }
    }
  }
}
