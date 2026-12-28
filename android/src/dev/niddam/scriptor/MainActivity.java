package dev.niddam.scriptor;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.PermissionRequest;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.Toast;
import android.window.OnBackInvokedDispatcher;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.UUID;

/** L'app web de `app/`, dans une fenêtre Android qui reçoit aussi les partages. */
public final class MainActivity extends Activity {
  private static final int CAMERA = 1;

  private final Bridge bridge = new Bridge(this);
  private WebView web;
  private PermissionRequest cameraRequest;

  @Override
  protected void onCreate(Bundle state) {
    super.onCreate(state);
    boolean shared = state == null && receive(getIntent());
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
    web.loadUrl(Relay.origin(this) + (shared ? "/#/partage" : "/"));
  }

  @Override
  protected void onNewIntent(Intent intent) {
    super.onNewIntent(intent);
    if (receive(intent)) {
      web.evaluateJavascript("window.dispatchEvent(new Event('scriptor-share'))", null);
    }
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
    web.destroy();
    super.onDestroy();
  }

  /** Écrit le partage sur le téléphone avant tout le reste : l'app le lira ensuite. */
  private boolean receive(Intent intent) {
    boolean replayed = (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
    if (!Intent.ACTION_SEND.equals(intent.getAction()) || replayed) return false;
    CharSequence text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
    if (text == null) return false;
    try {
      byte[] content = text.toString().getBytes(StandardCharsets.UTF_8);
      Store.shares(this).put(UUID.randomUUID().toString(), content);
      return true;
    } catch (IOException error) {
      Toast.makeText(this, "Partage impossible à garder. La mémoire est peut-être pleine.", Toast.LENGTH_LONG).show();
      return false;
    }
  }

  private void back() {
    if (web.canGoBack()) web.goBack();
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
    web.evaluateJavascript("window.dispatchEvent(new Event('scriptor-insets'))", null);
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
