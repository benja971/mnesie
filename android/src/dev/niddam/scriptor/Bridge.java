package dev.niddam.scriptor;

import android.app.Activity;
import android.util.Base64;
import android.view.View;
import android.view.inputmethod.InputMethodManager;
import android.webkit.JavascriptInterface;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Ce que l'app web demande à Android, sous le nom `ScriptorAndroid`. */
final class Bridge {
  static final String NAME = "ScriptorAndroid";

  private final Activity activity;
  private volatile double top;
  private volatile double bottom;

  Bridge(Activity activity) {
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

  /** Partages reçus d'Android, en JSON : `[{"id", "text"}]`. */
  @JavascriptInterface
  public String shares() throws IOException, JSONException {
    Store shares = Store.shares(activity);
    JSONArray waiting = new JSONArray();
    for (String id : shares.ids()) {
      String text = new String(shares.get(id), StandardCharsets.UTF_8);
      waiting.put(new JSONObject().put("id", id).put("text", text));
    }
    return waiting.toString();
  }

  @JavascriptInterface
  public void shareRead(String id) {
    Store.shares(activity).remove(id);
  }

  /** Confie une enveloppe à Android, qui la déposera si l'app n'y arrive pas. */
  @JavascriptInterface
  public void keep(String id, String envelope) throws IOException {
    Store.outbox(activity).put(id, Base64.decode(envelope, Base64.DEFAULT));
    OutboxJob.schedule(activity);
  }

  @JavascriptInterface
  public void delivered(String id) {
    Store.outbox(activity).remove(id);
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

  /** Rend la main à l'app d'où venait le partage. */
  @JavascriptInterface
  public void leave() {
    activity.runOnUiThread(() -> activity.moveTaskToBack(true));
  }
}
