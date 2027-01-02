package dev.niddam.mnesie;

import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.net.Uri;
import java.util.regex.Pattern;

/** Le relais appairé : son adresse, et le jeton qui permet d'y déposer un message. */
final class Relay {
  /** Origine de l'app avant l'appairage. Le nom réservé `.invalid` n'existe sur aucun réseau. */
  static final String UNPAIRED = "https://mnesie.invalid";

  private static final Pattern PAIRING =
      Pattern.compile("pair=v1\\.[A-Za-z0-9-]{1,64}\\.[A-Za-z0-9_-]+\\.[A-Za-z0-9_-]{43}");

  final String origin;
  final String token;

  private Relay(String origin, String token) {
    this.origin = origin;
    this.token = token;
  }

  static Relay current(Context context) {
    SharedPreferences saved = preferences(context);
    String origin = saved.getString("origin", null);
    return origin == null ? null : new Relay(origin, saved.getString("token", ""));
  }

  static String origin(Context context) {
    Relay relay = current(context);
    return relay == null ? UNPAIRED : relay.origin;
  }

  static boolean isPairing(Context context, String link) {
    Uri uri = Uri.parse(link.trim());
    String fragment = uri.getEncodedFragment();
    return isAllowed(context, uri) && fragment != null && PAIRING.matcher(fragment).matches();
  }

  /** Enregistre le relais d'un lien d'appairage. Rend `false` si le lien n'en est pas un. */
  static boolean pair(Context context, String link) {
    if (!isPairing(context, link)) return false;
    Uri uri = Uri.parse(link.trim());
    return preferences(context)
        .edit()
        .putString("origin", uri.getScheme() + "://" + uri.getEncodedAuthority())
        .putString("token", uri.getEncodedFragment().split("\\.")[2])
        .commit();
  }

  private static boolean isAllowed(Context context, Uri uri) {
    if (uri.getHost() == null || uri.getUserInfo() != null) return false;
    return "https".equals(uri.getScheme())
        || (isDebuggable(context) && "http".equals(uri.getScheme()) && "localhost".equals(uri.getHost()));
  }

  static boolean isDebuggable(Context context) {
    return (context.getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0;
  }

  private static SharedPreferences preferences(Context context) {
    return context.getSharedPreferences("relay", Context.MODE_PRIVATE);
  }
}
