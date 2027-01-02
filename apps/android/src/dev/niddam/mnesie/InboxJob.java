package dev.niddam.mnesie;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Reçoit les fiches, app fermée. Après un partage, une tâche prioritaire écoute le relais jusqu'à
 * l'arrivée de la fiche : Android la laisse tourner écran éteint. Le reste du temps, une petite
 * requête régulière regarde si quelque chose attend.
 */
public final class InboxJob extends JobService {
  private static final int FOLLOW = 2;
  private static final int CHECK = 3;
  private static final long CHECK_EVERY = 30 * 60_000;
  private static final long RETRY = 30_000;
  /** Un peu plus que `FOLLOW_MS` dans `packages/interface/phone.js`, qui s'arrête d'elle-même avant. */
  private static final long LIMIT = 12 * 60_000;
  private static final int TIMEOUT = 20_000;

  private final Handler main = new Handler(Looper.getMainLooper());
  /** La page qui reçoit, sans écran. Elle seule a la clé de déchiffrement. */
  private WebView page;

  static void follow(Context context) {
    JobScheduler scheduler = context.getSystemService(JobScheduler.class);
    // Android refuse une tâche prioritaire quand l'app a épuisé son temps du jour.
    if (scheduler.schedule(following(context, true)) == JobScheduler.RESULT_FAILURE) {
      scheduler.schedule(following(context, false));
    }
  }

  static void stopFollowing(Context context) {
    context.getSystemService(JobScheduler.class).cancel(FOLLOW);
  }

  static void checkRegularly(Context context) {
    JobScheduler scheduler = context.getSystemService(JobScheduler.class);
    JobInfo known = scheduler.getPendingJob(CHECK);
    // Reprogrammer repousserait la prochaine vérification.
    if (known != null && known.getIntervalMillis() == CHECK_EVERY) return;
    scheduler.schedule(job(context, CHECK).setPeriodic(CHECK_EVERY).build());
  }

  private static JobInfo following(Context context, boolean expedited) {
    return job(context, FOLLOW)
        .setExpedited(expedited)
        .setBackoffCriteria(RETRY, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
        .build();
  }

  private static JobInfo.Builder job(Context context, int id) {
    return new JobInfo.Builder(id, new ComponentName(context, InboxJob.class))
        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
        .setPersisted(true);
  }

  @Override
  public boolean onStartJob(JobParameters parameters) {
    if (Relay.current(this) == null) return false;
    if (parameters.getJobId() == FOLLOW) receive(parameters);
    else new Thread(() -> check(parameters)).start();
    return true;
  }

  @Override
  public boolean onStopJob(JobParameters parameters) {
    if (parameters.getJobId() == FOLLOW) close();
    return true;
  }

  @Override
  public void onDestroy() {
    close();
    super.onDestroy();
  }

  private void check(JobParameters parameters) {
    try {
      boolean isFollowing = getSystemService(JobScheduler.class).getPendingJob(FOLLOW) != null;
      if (!isFollowing && isSomethingWaiting(Relay.current(this))) follow(this);
    } catch (IOException | JSONException error) {
      // La prochaine vérification réessaiera.
    }
    jobFinished(parameters, false);
  }

  private static boolean isSomethingWaiting(Relay relay) throws IOException, JSONException {
    URL url = new URL(relay.origin + "/v1/messages");
    HttpURLConnection connection = (HttpURLConnection) url.openConnection();
    try {
      connection.setRequestProperty("Authorization", "Bearer " + relay.token);
      connection.setConnectTimeout(TIMEOUT);
      connection.setReadTimeout(TIMEOUT);
      connection.setInstanceFollowRedirects(false);
      if (connection.getResponseCode() != HttpURLConnection.HTTP_OK) return false;
      try (InputStream body = connection.getInputStream()) {
        String inbox = new String(body.readAllBytes(), StandardCharsets.UTF_8);
        return new JSONObject(inbox).getJSONArray("messages").length() > 0;
      }
    } finally {
      connection.disconnect();
    }
  }

  private void receive(JobParameters parameters) {
    close();
    WebView opened = new WebView(this);
    page = opened;
    opened.getSettings().setJavaScriptEnabled(true);
    opened.getSettings().setDomStorageEnabled(true);
    opened.getSettings().setAllowFileAccess(false);
    opened.getSettings().setAllowContentAccess(false);
    opened.addJavascriptInterface(new Receiver(parameters, opened), Bridge.NAME);
    opened.setWebViewClient(new Files(parameters));
    main.postDelayed(() -> finish(parameters, opened, false), LIMIT);
    opened.loadUrl(Relay.origin(this) + "/background.html");
  }

  /** Sans effet si cette page a déjà laissé sa place. */
  private void finish(JobParameters parameters, WebView finished, boolean retry) {
    if (page != finished) return;
    close();
    jobFinished(parameters, retry);
  }

  private void close() {
    if (page == null) return;
    main.removeCallbacksAndMessages(null);
    page.destroy();
    page = null;
  }

  /** Ce que `packages/interface/background.js` demande à Android. */
  private final class Receiver extends Envelopes {
    private final JobParameters parameters;
    private final WebView from;

    Receiver(JobParameters parameters, WebView from) {
      super(InboxJob.this);
      this.parameters = parameters;
      this.from = from;
    }

    @JavascriptInterface
    public void received(boolean retry) {
      main.post(() -> finish(parameters, from, retry));
    }
  }

  private final class Files extends WebViewClient {
    private final AppFiles files = new AppFiles(getAssets());
    private final JobParameters parameters;

    Files(JobParameters parameters) {
      this.parameters = parameters;
    }

    @Override
    public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
      Uri url = request.getUrl();
      return files.respond(url, Relay.origin(InboxJob.this));
    }

    /** Sans cette réponse, Android arrêterait toute l'app. */
    @Override
    public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
      finish(parameters, view, true);
      return true;
    }
  }
}
