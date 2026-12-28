package dev.niddam.scriptor;

import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import java.io.IOException;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.Set;

/**
 * Dépose les enveloppes en attente dès que le réseau revient, même app fermée ou téléphone
 * redémarré. Le relais reconnaît un renvoi : l'app peut donc déposer la même enveloppe.
 */
public final class OutboxJob extends JobService {
  private static final int ID = 1;
  /** L'app ouverte envoie elle-même : ce délai lui laisse le temps de le faire. */
  private static final long DELAY = 3_000;
  private static final long RETRY = 30_000;
  private static final int TIMEOUT = 20_000;
  /** Reçu, ou refusé pour toujours : l'app relit la réponse et l'affiche à l'ouverture. */
  private static final Set<Integer> SETTLED = Set.of(200, 201, 400, 404, 409, 413);
  private static final int REVOKED = 401;

  private volatile boolean stopped;

  static void schedule(Context context) {
    JobInfo job =
        new JobInfo.Builder(ID, new ComponentName(context, OutboxJob.class))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .setMinimumLatency(DELAY)
            .setBackoffCriteria(RETRY, JobInfo.BACKOFF_POLICY_LINEAR)
            .setPersisted(true)
            .build();
    context.getSystemService(JobScheduler.class).schedule(job);
  }

  @Override
  public boolean onStartJob(JobParameters parameters) {
    stopped = false;
    new Thread(() -> jobFinished(parameters, !deliverAll())).start();
    return true;
  }

  @Override
  public boolean onStopJob(JobParameters parameters) {
    stopped = true;
    return true;
  }

  /** Rend `true` s'il ne reste rien à retenter. */
  private boolean deliverAll() {
    Relay relay = Relay.current(this);
    if (relay == null) return true;
    Store outbox = Store.outbox(this);
    for (String id : outbox.ids()) {
      if (stopped) return false;
      try {
        int status = deliver(relay, id, outbox.get(id));
        if (status == REVOKED) return true;
        if (!SETTLED.contains(status)) return false;
        outbox.remove(id);
      } catch (java.io.FileNotFoundException error) {
        // L'app vient de l'envoyer.
      } catch (IOException error) {
        return false;
      }
    }
    return true;
  }

  private static int deliver(Relay relay, String id, byte[] envelope) throws IOException {
    URL url = new URL(relay.origin + "/v1/devices/laptop/messages/" + id);
    HttpURLConnection connection = (HttpURLConnection) url.openConnection();
    try {
      connection.setRequestMethod("PUT");
      connection.setRequestProperty("Authorization", "Bearer " + relay.token);
      connection.setConnectTimeout(TIMEOUT);
      connection.setReadTimeout(TIMEOUT);
      connection.setInstanceFollowRedirects(false);
      connection.setDoOutput(true);
      connection.setFixedLengthStreamingMode(envelope.length);
      connection.getOutputStream().write(envelope);
      return connection.getResponseCode();
    } finally {
      connection.disconnect();
    }
  }
}
