package dev.niddam.scriptor;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;
import java.util.Locale;
import java.util.Set;
import java.util.UUID;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Partages écrits sur le téléphone avant tout le reste, l'un de ces trois objets JSON :
 * `{text, title}`, `{file: {name, mime, size, sha256}}` ou `{error}`.
 */
final class Shares {
  private static final long MAX_BYTES = 50L * 1024 * 1024;
  private static final int BUFFER = 64 * 1024;
  private static final Set<String> MARKDOWN = Set.of("md", "markdown");
  private static final Set<String> TEXT = Set.of("txt", "text", "csv", "log");

  private final Context context;
  private final Store shares;
  private final Store files;

  Shares(Context context) {
    this.context = context;
    shares = Store.shares(context);
    files = Store.files(context);
  }

  void addText(String text, String title) throws IOException {
    put(UUID.randomUUID().toString(), json("text", text, "title", title == null ? "" : title));
  }

  /** Copie un fichier d'une autre app. Un refus est gardé aussi : l'app l'affichera. */
  void addFile(Uri uri, String declared) throws IOException {
    String id = UUID.randomUUID().toString();
    String name = nameOf(uri);
    String mime = mimeOf(name, declared);
    if (mime == null) {
      put(id, json("error", "Scriptor garde les liens, les PDF et les textes, pas ce type de fichier."));
      return;
    }
    files.prepare();
    File copy = files.file(id);
    MessageDigest digest = sha256();
    long size = 0;
    try (InputStream input = context.getContentResolver().openInputStream(uri);
        FileOutputStream output = new FileOutputStream(copy)) {
      if (input == null) throw new IOException("Fichier illisible");
      byte[] buffer = new byte[BUFFER];
      for (int read = input.read(buffer); read >= 0; read = input.read(buffer)) {
        size += read;
        if (size > MAX_BYTES) break;
        digest.update(buffer, 0, read);
        output.write(buffer, 0, read);
      }
      output.getFD().sync();
    } catch (IOException | SecurityException error) {
      copy.delete();
      put(id, json("error", "Ce fichier n'a pas pu être lu. Partage-le de nouveau."));
      return;
    }
    if (size == 0 || size > MAX_BYTES) {
      copy.delete();
      put(id, json("error", size == 0 ? "Ce fichier est vide." : "Ce fichier dépasse 50 Mo."));
      return;
    }
    String hash = HexFormat.of().formatHex(digest.digest());
    put(id, json("file", json("name", name, "mime", mime, "size", size, "sha256", hash)));
  }

  JSONArray waiting() throws IOException, JSONException {
    JSONArray waiting = new JSONArray();
    for (String id : shares.ids()) {
      waiting.put(parse(new String(shares.get(id), StandardCharsets.UTF_8)).put("id", id));
    }
    return waiting;
  }

  byte[] read(String id, long offset, int length) throws IOException {
    try (RandomAccessFile file = new RandomAccessFile(files.file(id), "r")) {
      byte[] part = new byte[(int) Math.min(length, file.length() - offset)];
      file.seek(offset);
      file.readFully(part);
      return part;
    }
  }

  void remove(String id) {
    shares.remove(id);
    files.remove(id);
  }

  /** La première version de l'app écrivait le texte seul. */
  private static JSONObject parse(String content) throws JSONException {
    try {
      JSONObject share = new JSONObject(content);
      if (share.has("text") || share.has("file") || share.has("error")) return share;
    } catch (JSONException ignored) {
      // Un texte seul.
    }
    return new JSONObject().put("text", content);
  }

  private void put(String id, JSONObject share) throws IOException {
    shares.put(id, share.toString().getBytes(StandardCharsets.UTF_8));
  }

  private String nameOf(Uri uri) {
    String[] columns = {OpenableColumns.DISPLAY_NAME};
    if (ContentResolver.SCHEME_CONTENT.equals(uri.getScheme())) {
      try (Cursor cursor = context.getContentResolver().query(uri, columns, null, null, null)) {
        if (cursor != null && cursor.moveToFirst() && cursor.getString(0) != null) {
          return cursor.getString(0);
        }
      } catch (RuntimeException ignored) {
        // L'autre app ne donne pas de nom.
      }
    }
    String last = uri.getLastPathSegment();
    return last == null ? "Document" : last;
  }

  /** Rend `null` si Scriptor ne sait pas lire ce fichier. */
  private static String mimeOf(String name, String declared) {
    String extension = name.substring(name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT);
    String type = declared == null ? "" : declared.toLowerCase(Locale.ROOT);
    if (type.equals("application/pdf") || extension.equals("pdf")) return "application/pdf";
    if (type.contains("markdown") || MARKDOWN.contains(extension)) return "text/markdown";
    return type.startsWith("text/") || TEXT.contains(extension) ? "text/plain" : null;
  }

  private static MessageDigest sha256() {
    try {
      return MessageDigest.getInstance("SHA-256");
    } catch (NoSuchAlgorithmException error) {
      throw new IllegalStateException(error);
    }
  }

  private static JSONObject json(Object... pairs) {
    try {
      JSONObject object = new JSONObject();
      for (int at = 0; at < pairs.length; at += 2) object.put((String) pairs[at], pairs[at + 1]);
      return object;
    } catch (JSONException error) {
      throw new IllegalStateException(error);
    }
  }
}
