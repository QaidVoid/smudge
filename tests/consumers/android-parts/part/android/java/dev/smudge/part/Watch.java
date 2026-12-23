package dev.smudge.part;

import android.app.Service;
import android.content.Intent;
import android.os.IBinder;

/** A service that only the manifest names. */
public final class Watch extends Service {
    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
