package dev.niddam.mnesie;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.os.Build;
import android.util.Base64;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.inputmethod.InputMethodManager;
import android.webkit.JavascriptInterface;
import java.io.IOException;
import org.json.JSONException;
import org.json.JSONObject;

/** Ce que l'app web demande à Android, sous le nom `MnesieAndroid`. */
final class Bridge extends Envelopes {
  static final String NAME = "MnesieAndroid";

  private final Activity activity;
  private volatile double top;
  private volatile double bottom;

  Bridge(Activity activity) {
    super(activity);
    this.activity = activity;
  }

  void setInsets(double top, double bottom) {
    this.top = top;
    this.bottom = bottom;
  }

  /** Retient le relais d'un lien d'appairage. L'app ouvre ensuite ce lien elle-même. */
  @JavascriptInterface
  public boolean pair(String link) {
    if (!Relay.pair(activity, link)) return false;
    // Ces enveloppes étaient chiffrées avec la clé précédente.
    Store.outbox(activity).clear();
    return true;
  }

  /** Partages reçus d'Android, en JSON : voir {@link Shares}. */
  @JavascriptInterface
  public String shares() throws IOException, JSONException {
    return new Shares(activity).waiting().toString();
  }

  @JavascriptInterface
  public void shareRead(String id) {
    new Shares(activity).remove(id);
  }

  /** Un morceau, en base64, du fichier d'un partage. */
  @JavascriptInterface
  public String readPart(String id, double offset, int length) throws IOException {
    return Base64.encodeToString(new Shares(activity).read(id, (long) offset, length), Base64.NO_WRAP);
  }

  /** Un partage attend sa fiche, et l'app quitte l'écran : Android la recevra. */
  @JavascriptInterface
  public void follow() {
    InboxJob.follow(activity);
  }

  /** Hauteur des barres système en pixels CSS, sous lesquelles l'app dessine. */
  @JavascriptInterface
  public String insets() throws JSONException {
    return new JSONObject().put("top", top).put("bottom", bottom).toString();
  }

  /** Ouvre le clavier sur le champ choisi par la page. */
  @JavascriptInterface
  public void showKeyboard() {
    activity.runOnUiThread(
        () -> {
          View web = activity.getCurrentFocus();
          if (web == null) return;
          activity.getSystemService(InputMethodManager.class).showSoftInput(web, 0);
        });
  }

  /** Copie un texte. Rend `true` si Android l'affiche déjà lui-même, depuis la version 13. */
  @JavascriptInterface
  public boolean copy(String text) {
    activity
        .getSystemService(ClipboardManager.class)
        .setPrimaryClip(ClipData.newPlainText("Mnésie", text));
    return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU;
  }

  /** La vibration d'un appui long. */
  @JavascriptInterface
  public void tap() {
    activity.runOnUiThread(
        () ->
            activity
                .getWindow()
                .getDecorView()
                .performHapticFeedback(HapticFeedbackConstants.LONG_PRESS));
  }

  /** Rend la main à l'app d'où venait le partage. */
  @JavascriptInterface
  public void leave() {
    activity.runOnUiThread(() -> activity.moveTaskToBack(true));
  }
}
