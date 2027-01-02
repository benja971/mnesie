package dev.niddam.mnesie;

import android.content.Context;
import android.util.Base64;
import android.webkit.JavascriptInterface;
import java.io.IOException;

/** Ce dont `packages/interface/phone.js` a besoin pour envoyer un message, avec ou sans écran. */
class Envelopes {
  private final Context context;

  Envelopes(Context context) {
    this.context = context;
  }

  /** Confie une enveloppe à Android, qui la déposera si l'app n'y arrive pas. */
  @JavascriptInterface
  public final void keep(String id, String envelope) throws IOException {
    Store.outbox(context).put(id, Base64.decode(envelope, Base64.DEFAULT));
    OutboxJob.schedule(context);
  }

  @JavascriptInterface
  public final void delivered(String id) {
    Store.outbox(context).remove(id);
  }
}
