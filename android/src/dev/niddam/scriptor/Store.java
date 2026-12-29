package dev.niddam.scriptor;

import android.content.Context;
import android.util.AtomicFile;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.regex.Pattern;
import java.util.stream.Collectors;

/** Un dossier de petits fichiers, un par identifiant, écrits en entier ou pas du tout. */
final class Store {
  private static final Pattern ID = Pattern.compile("[A-Za-z0-9-]{1,64}");

  private final File directory;

  private Store(Context context, String name) {
    directory = new File(context.getFilesDir(), name);
  }

  /** Textes partagés que l'app n'a pas encore lus. */
  static Store shares(Context context) {
    return new Store(context, "shares");
  }

  /** Fichiers partagés que l'app n'a pas encore lus. */
  static Store files(Context context) {
    return new Store(context, "files");
  }

  /** Enveloppes chiffrées que le relais n'a pas encore reçues. */
  static Store outbox(Context context) {
    return new Store(context, "outbox");
  }

  void put(String id, byte[] content) throws IOException {
    prepare();
    AtomicFile file = new AtomicFile(file(id));
    FileOutputStream output = file.startWrite();
    try {
      output.write(content);
      file.finishWrite(output);
    } catch (IOException error) {
      file.failWrite(output);
      throw error;
    }
  }

  void prepare() throws IOException {
    if (!directory.isDirectory() && !directory.mkdirs()) {
      throw new IOException("Dossier impossible à créer : " + directory);
    }
  }

  byte[] get(String id) throws IOException {
    return new AtomicFile(file(id)).readFully();
  }

  void remove(String id) {
    new AtomicFile(file(id)).delete();
  }

  void clear() {
    ids().forEach(this::remove);
  }

  /** Du plus ancien au plus récent. */
  List<String> ids() {
    File[] files = directory.listFiles((parent, name) -> ID.matcher(name).matches());
    if (files == null) return List.of();
    Arrays.sort(files, Comparator.comparingLong(File::lastModified));
    return Arrays.stream(files).map(File::getName).collect(Collectors.toList());
  }

  File file(String id) {
    if (!ID.matcher(id).matches()) throw new IllegalArgumentException("Identifiant invalide");
    return new File(directory, id);
  }
}
