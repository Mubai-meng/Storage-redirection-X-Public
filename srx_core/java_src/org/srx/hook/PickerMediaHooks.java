package org.srx.hook;

import android.content.ContentProvider;
import android.content.Context;
import android.database.Cursor;
import android.database.DatabaseUtils;
import android.database.sqlite.SQLiteDatabase;
import android.database.sqlite.SQLiteException;
import android.net.Uri;
import android.provider.MediaStore;
import android.text.TextUtils;
import android.util.Log;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.concurrent.atomic.AtomicInteger;

public final class PickerMediaHooks extends Hooker {
  private static final String LOCAL_AUTHORITY = "com.coloros.gallery3d.photopicker";
  private static final int MAX_QUERY_IDS = 900;
  private static final ThreadLocal<Request> REQUEST = new ThreadLocal<>();
  private static final AtomicInteger FILTER_COUNT = new AtomicInteger();
  private static boolean isInstalled;
  private final Method appendWhere;
  private final Field database;

  private PickerMediaHooks(Method appendWhere, Field database) {
    this.appendWhere = appendWhere;
    this.database = database;
  }

  static synchronized void installOn(Class<?> providerClass) {
    if (isInstalled)
      return;
    String prefix = providerClass.getPackage().getName() + ".photopicker.v2.";
    try {
      ClassLoader loader = providerClass.getClassLoader();
      Class<?> query = Class.forName(prefix + "model.MediaQuery", false, loader);
      Class<?> builder = Class.forName(prefix + "sqlite.SelectSQLiteQueryBuilder", false, loader);
      Class<?> table = Class.forName(prefix + "sqlite.PickerSQLConstants$Table", false, loader);
      Method where = query.getDeclaredMethod("addWhereClause", builder, table,
          String.class, String.class, boolean.class, int.class);
      Method append = builder.getDeclaredMethod("appendWhereStandalone", String.class);
      Field database = builder.getSuperclass().getDeclaredField("mSQLiteDatabase");
      append.setAccessible(true);
      database.setAccessible(true);
      isInstalled = Hooker.installCallback(where, new PickerMediaHooks(append, database),
          "pickerCallback");
      if (isInstalled)
        Log.i("SRX", "picker mounted media filter installed");
    } catch (ReflectiveOperationException error) {
      Log.w("SRX", "picker mounted media filter installation", error);
    }
  }

  static boolean isPickerQuery(Object[] args) {
    if (args.length == 0 || !(args[0] instanceof Uri))
      return false;
    Uri uri = (Uri) args[0];
    List<String> segments = uri.getPathSegments();
    return "media".equals(uri.getAuthority()) && segments.size() >= 3
        && "picker_internal".equals(segments.get(0)) && "v2".equals(segments.get(1));
  }

  static Object query(Hooker hooker, Object[] args) throws Throwable {
    if (REQUEST.get() != null)
      return hooker.callBackup(args);
    REQUEST.set(new Request(((ContentProvider) args[0]).getContext()));
    try {
      return hooker.callBackup(args);
    } finally {
      REQUEST.remove();
    }
  }

  public Object pickerCallback(Object[] args) throws Throwable {
    Object result = callBackup(args);
    Request request = REQUEST.get();
    if (request == null || !LOCAL_AUTHORITY.equals(args[3]) || (Integer) args[6] == 101)
      return result;
    String table = ((Enum<?>) args[2]).name();
    if (!"MEDIA".equals(table) && !"ALBUM_MEDIA".equals(table))
      return result;
    String missingIds = request.missingIds((SQLiteDatabase) database.get(args[1]));
    if (missingIds.isEmpty())
      return result;
    // 同一谓词用于媒体页、翻页键及计数，避免过滤整页后产生黑色占位。
    String clause = table + ".cloud_id IS NOT NULL OR " + table + ".local_id IS NULL OR "
        + table + ".local_id NOT IN (" + missingIds + ")";
    try {
      appendWhere.invoke(args[1], clause);
    } catch (InvocationTargetException error) {
      throw error.getCause();
    }
    return result;
  }

  private static final class Request {
    final Context context;
    boolean isLoaded;
    String missingIds = "";

    Request(Context context) {
      this.context = context;
    }

    String missingIds(SQLiteDatabase pickerDatabase) {
      if (isLoaded)
        return missingIds;
      isLoaded = true;
      try {
        Set<String> missing = readLocalIds(pickerDatabase);
        if (missing.isEmpty())
          return missingIds;
        removeMountedIds(missing);
        StringBuilder ids = new StringBuilder();
        for (String id : missing) {
          if (ids.length() > 0)
            ids.append(',');
          DatabaseUtils.appendEscapedSQLString(ids, id);
        }
        missingIds = ids.toString();
        if (!missing.isEmpty()) {
          int count = FILTER_COUNT.incrementAndGet();
          if (count <= 16 || count % 128 == 0)
            Log.i("SRX", "picker unavailable local media count=" + missing.size());
        }
      } catch (SQLiteException error) {
        Log.w("SRX", "picker mounted media lookup", error);
      }
      return missingIds;
    }

    private Set<String> readLocalIds(SQLiteDatabase database) {
      HashSet<String> ids = new HashSet<>();
      try (Cursor cursor = database.rawQuery(
               "SELECT local_id FROM media WHERE local_id IS NOT NULL AND cloud_id IS NULL"
                   + " UNION SELECT local_id FROM album_media WHERE local_id IS NOT NULL", null)) {
        while (cursor.moveToNext())
          ids.add(cursor.getString(0));
      }
      return ids;
    }

    private void removeMountedIds(Set<String> missing) {
      if (missing.isEmpty())
        return;
      Set<String> volumes = MediaStore.getExternalVolumeNames(context);
      if (volumes.isEmpty())
        return;
      StringBuilder mountedVolumes = new StringBuilder();
      for (String volume : volumes) {
        if (mountedVolumes.length() > 0)
          mountedVolumes.append(',');
        DatabaseUtils.appendEscapedSQLString(mountedVolumes, volume);
      }
      ArrayList<String> candidates = new ArrayList<>(missing);
      // 直接只读索引，避免照片选择器的 Binder 身份和应用授权影响系统侧可用性判定。
      try (SQLiteDatabase database = SQLiteDatabase.openDatabase(
               context.getDatabasePath("external.db").getPath(), null, SQLiteDatabase.OPEN_READONLY)) {
        for (int start = 0; start < candidates.size(); start += MAX_QUERY_IDS) {
          int end = Math.min(start + MAX_QUERY_IDS, candidates.size());
          String[] ids = candidates.subList(start, end).toArray(new String[0]);
          String selection = "_id IN ("
              + TextUtils.join(",", Collections.nCopies(ids.length, "?"))
              + ") AND volume_name IN (" + mountedVolumes + ")";
          try (Cursor cursor = database.query("files", new String[] {"_id"}, selection,
                   ids, null, null, null)) {
            while (cursor.moveToNext())
              missing.remove(Long.toString(cursor.getLong(0)));
          }
          if (missing.isEmpty())
            return;
        }
      }
    }
  }
}
