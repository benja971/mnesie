package dev.niddam.mnesie;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.ContentResolver;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.PermissionRequest;
import android.webkit.WebBackForwardList;
import android.webkit.WebChromeClient;
import android.webkit.WebHistoryItem;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.Toast;
import android.window.OnBackInvokedDispatcher;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** L'app web de `packages/interface/`, dans une fenêtre Android qui reçoit aussi les partages. */
public final class MainActivity extends Activity {
  private static final int CAMERA = 1;
  private static final String COPYING = "/#/partage-lecture";

  private final Bridge bridge = new Bridge(this);
  private WebView web;
  private PermissionRequest cameraRequest;
  private AlertDialog invitation;

  @Override
  protected void onCreate(Bundle state) {
    super.onCreate(state);
    String shared = state == null ? receive(getIntent()) : null;
    WebView.setWebContentsDebuggingEnabled(Relay.isDebuggable(this));
    web = new WebView(this);
    web.setBackgroundColor(getColor(R.color.ground));
    WebSettings settings = web.getSettings();
    settings.setJavaScriptEnabled(true);
    settings.setDomStorageEnabled(true);
    settings.setMediaPlaybackRequiresUserGesture(false);
    settings.setAllowFileAccess(false);
    settings.setAllowContentAccess(false);
    web.addJavascriptInterface(bridge, Bridge.NAME);
    web.setWebViewClient(new Pages());
    web.setWebChromeClient(new Camera());

    FrameLayout frame = new FrameLayout(this);
    frame.addView(web);
    frame.setOnApplyWindowInsetsListener(this::placeAroundBars);
    setContentView(frame);
    getOnBackInvokedDispatcher()
        .registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::back);
    web.loadUrl(Relay.origin(this) + (shared == null ? "/" : shared));
    if (state == null) receiveInvitation(getIntent());
  }

  @Override
  protected void onNewIntent(Intent intent) {
    super.onNewIntent(intent);
    String shared = receive(intent);
    if (COPYING.equals(shared)) web.evaluateJavascript("location.hash = '" + COPYING.substring(2) + "'", null);
    else if (shared != null) announceShares();
    else receiveInvitation(intent);
  }

  /** À l'écran, l'app reçoit elle-même. */
  @Override
  protected void onStart() {
    super.onStart();
    InboxJob.stopFollowing(this);
    InboxJob.checkRegularly(this);
  }

  @Override
  protected void onResume() {
    super.onResume();
    web.onResume();
  }

  @Override
  protected void onPause() {
    web.onPause();
    super.onPause();
  }

  @Override
  protected void onDestroy() {
    if (invitation != null) invitation.dismiss();
    web.destroy();
    super.onDestroy();
  }

  /**
   * Un lien d'appairage, ouvert par l'appareil photo ou par la page d'un relais. N'importe quelle
   * page peut en contenir un : rien n'est relié sans l'accord de la personne.
   */
  private void receiveInvitation(Intent intent) {
    boolean replayed = (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
    if (replayed || !Intent.ACTION_VIEW.equals(intent.getAction())) return;
    String link = "mnesie".equals(intent.getScheme()) ? intent.getStringExtra("link") : intent.getDataString();
    // Un simple lien vers l'app web ouvre l'app, sans rien de plus.
    if (link == null || !link.contains("#pair=")) return;
    if (!Relay.isPairing(this, link)) {
      Toast.makeText(this, "Ce lien d'appairage n'est pas complet. Scanne de nouveau le code.", Toast.LENGTH_LONG).show();
      return;
    }
    boolean replaces = Relay.current(this) != null;
    if (invitation != null) invitation.dismiss();
    invitation =
        new AlertDialog.Builder(this)
            .setTitle(replaces ? "Changer de PC ?" : "Relier cet appareil à ton PC ?")
            .setMessage(
                (replaces ? "Les fiches reçues jusqu'ici seront remplacées par celles du nouveau PC, et un partage pas encore envoyé sera perdu.\n\n" : "")
                    + "Accepte seulement si tu viens de scanner le code affiché par Mnésie sur ton PC.\n\nRelais : "
                    + Uri.parse(link).getHost())
            .setNegativeButton("Annuler", null)
            .setPositiveButton("Relier", (dialog, button) -> pair(link))
            .show();
  }

  private void pair(String link) {
    if (bridge.pair(link)) web.loadUrl(link);
  }

  /** Rend l'écran à ouvrir pour un partage reçu, ou `null`. */
  private String receive(Intent intent) {
    boolean replayed = (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
    String action = intent.getAction();
    boolean several = Intent.ACTION_SEND_MULTIPLE.equals(action);
    if (replayed || !(several || Intent.ACTION_SEND.equals(action))) return null;
    List<Uri> files = new ArrayList<>();
    if (several) {
      List<Uri> streams = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri.class);
      if (streams != null) files.addAll(streams);
    } else {
      Uri stream = intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class);
      if (stream != null) files.add(stream);
    }
    files.removeIf(uri -> !isFromAnotherApp(uri));
    if (!files.isEmpty()) {
      copy(files, intent.getType());
      return COPYING;
    }
    CharSequence text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
    if (text == null) return null;
    try {
      new Shares(this).addText(text.toString(), intent.getStringExtra(Intent.EXTRA_SUBJECT));
      return "/#/partage";
    } catch (IOException error) {
      tellFailure();
      return null;
    }
  }

  /** Une autre app ne doit pas pouvoir faire lire les fichiers privés de Mnésie. */
  private static boolean isFromAnotherApp(Uri uri) {
    return ContentResolver.SCHEME_CONTENT.equals(uri.getScheme());
  }

  /** Un gros fichier, ou un fichier en ligne, prend du temps : jamais sur le fil de l'écran. */
  private void copy(List<Uri> files, String type) {
    new Thread(
            () -> {
              Shares shares = new Shares(this);
              try {
                for (Uri file : files) {
                  String declared = getContentResolver().getType(file);
                  shares.addFile(file, declared == null ? type : declared);
                }
              } catch (IOException error) {
                runOnUiThread(this::tellFailure);
              }
              runOnUiThread(this::announceShares);
            })
        .start();
  }

  private void announceShares() {
    if (!isDestroyed()) {
      web.evaluateJavascript("window.dispatchEvent(new Event('mnesie-share'))", null);
    }
  }

  private void tellFailure() {
    Toast.makeText(this, "Partage impossible à garder. La mémoire est peut-être pleine.", Toast.LENGTH_LONG).show();
  }

  /** La page d'avant l'appairage n'existe plus à cette adresse : le geste retour s'arrête avant elle. */
  private void back() {
    WebBackForwardList history = web.copyBackForwardList();
    WebHistoryItem previous = history.getItemAtIndex(history.getCurrentIndex() - 1);
    if (previous != null && previous.getUrl().startsWith(Relay.origin(this) + "/")) web.goBack();
    else moveTaskToBack(true);
  }

  /** L'app dessine sous les barres du haut et du bas, et s'arrête au-dessus du clavier. */
  private WindowInsets placeAroundBars(View view, WindowInsets insets) {
    Insets bars =
        insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
    int keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom;
    view.setPadding(bars.left, 0, bars.right, keyboard);
    double density = getResources().getDisplayMetrics().density;
    bridge.setInsets(bars.top / density, keyboard > 0 ? 0 : bars.bottom / density);
    web.evaluateJavascript("window.dispatchEvent(new Event('mnesie-insets'))", null);
    return WindowInsets.CONSUMED;
  }

  @Override
  public void onRequestPermissionsResult(int request, String[] names, int[] results) {
    super.onRequestPermissionsResult(request, names, results);
    if (request != CAMERA || cameraRequest == null) return;
    boolean granted = results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
    if (granted) cameraRequest.grant(new String[] {PermissionRequest.RESOURCE_VIDEO_CAPTURE});
    else cameraRequest.deny();
    cameraRequest = null;
  }

  private final class Pages extends WebViewClient {
    private final AppFiles files = new AppFiles(getAssets());

    @Override
    public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
      return files.respond(request.getUrl(), Relay.origin(MainActivity.this));
    }

    /** Un lien vers un autre site s'ouvre dans son app, Instagram par exemple. */
    @Override
    public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
      Uri url = request.getUrl();
      String origin = url.getScheme() + "://" + url.getEncodedAuthority();
      if (origin.equals(Relay.origin(MainActivity.this))) return false;
      if ("https".equals(url.getScheme()) || "http".equals(url.getScheme())) {
        try {
          startActivity(new Intent(Intent.ACTION_VIEW, url));
        } catch (ActivityNotFoundException error) {
          Toast.makeText(MainActivity.this, "Aucune app n'ouvre ce lien.", Toast.LENGTH_LONG).show();
        }
      }
      return true;
    }
  }

  private final class Camera extends WebChromeClient {
    @Override
    public void onPermissionRequest(PermissionRequest request) {
      boolean onlyVideo =
          Arrays.equals(request.getResources(), new String[] {PermissionRequest.RESOURCE_VIDEO_CAPTURE});
      if (!onlyVideo) {
        request.deny();
      } else if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
        request.grant(request.getResources());
      } else {
        cameraRequest = request;
        requestPermissions(new String[] {Manifest.permission.CAMERA}, CAMERA);
      }
    }
  }
}
