package dev.niddam.scriptor;

import android.content.res.AssetManager;
import android.net.Uri;
import android.webkit.MimeTypeMap;
import android.webkit.WebResourceResponse;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Map;

/**
 * Sert les fichiers de l'app depuis l'APK, à l'adresse du relais. Seules les routes `/v1`
 * vont sur le réseau : le relais ne peut donc pas remplacer le code de l'app.
 */
final class AppFiles {
  private static final Map<String, String> HEADERS =
      Map.of(
          "Content-Security-Policy",
          "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self';"
              + " img-src 'self' blob: data:; media-src 'self' blob:; connect-src 'self';"
              + " base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
          "X-Content-Type-Options",
          "nosniff",
          "Cache-Control",
          "no-store");

  private final AssetManager assets;

  AppFiles(AssetManager assets) {
    this.assets = assets;
  }

  /** `null` laisse la requête partir sur le réseau. */
  WebResourceResponse respond(Uri url, String origin) {
    if (!origin.equals(url.getScheme() + "://" + url.getEncodedAuthority())) return null;
    String path = url.getPath() == null ? "/" : url.getPath();
    if (path.startsWith("/v1/")) return null;
    String file = path.equals("/") ? "index.html" : path.substring(1);
    try {
      InputStream content = assets.open("app/" + file);
      return new WebResourceResponse(mime(file), "utf-8", 200, "OK", HEADERS, content);
    } catch (IOException error) {
      InputStream nothing = new ByteArrayInputStream(new byte[0]);
      return new WebResourceResponse("text/plain", "utf-8", 404, "Not Found", HEADERS, nothing);
    }
  }

  private static String mime(String file) {
    String extension = file.substring(file.lastIndexOf('.') + 1);
    return switch (extension) {
      case "js" -> "text/javascript";
      case "webmanifest" -> "application/manifest+json";
      case "woff2" -> "font/woff2";
      default -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension);
    };
  }
}
