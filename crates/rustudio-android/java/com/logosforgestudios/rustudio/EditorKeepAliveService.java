package com.logosforgestudios.rustudio;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.util.Log;

/**
 * Foreground Service that raises the editor's process priority while a place is
 * open, so switching to another app and coming back lands in the same place,
 * with the same undo history and the same unsaved edits, instead of in a process
 * the system reclaimed and a cold start from the autosave.
 *
 * Android keeps a backgrounded process at "cached" priority, which is the first
 * thing the low-memory killer takes on a 4 GB phone. A foreground service moves
 * the process up to "foreground service" priority and shows the ongoing
 * notification Android requires for it. It is not a guarantee: the system can
 * still kill the process, and the notification stays visible for as long as a
 * place is open.
 *
 * Started and stopped from Rust (src/android/lifecycle.rs) through
 * RustudioActivity.setEditorKeepAliveServiceActive, while the app is in the
 * foreground: Android 12+ refuses a background start of a foreground service.
 *
 * Every foreground-service and notification call is guarded so a missing
 * notification permission or an OEM restriction never crashes the process, the
 * same way DiscordPresenceService does it.
 */
public class EditorKeepAliveService extends Service {
    public static final String ACTION_START =
            "com.logosforgestudios.rustudio.action.EDITOR_KEEPALIVE_START";
    public static final String ACTION_STOP =
            "com.logosforgestudios.rustudio.action.EDITOR_KEEPALIVE_STOP";

    private static final String TAG = "RustudioKeepAlive";
    private static final String CHANNEL_ID = "rustudio_editor_open";
    private static final String CHANNEL_NAME = "Rustudio is open";
    private static final String CHANNEL_DESC =
            "Keeps the open place in memory while Rustudio is in the background";
    private static final int NOTIFICATION_ID = 0x52534B50;

    @Override
    public void onCreate() {
        super.onCreate();
        ensureNotificationChannel();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && ACTION_STOP.equals(intent.getAction())) {
            stopForegroundSafe();
            stopSelf();
            return START_NOT_STICKY;
        }
        startForegroundSafe();
        // Not sticky: if the process is killed anyway there is no editor behind
        // the notification to come back to, so the notification must not
        // outlive it. The next launch starts the editor from its autosave.
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        stopForegroundSafe();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void ensureNotificationChannel() {
        if (Build.VERSION.SDK_INT < 26) {
            return;
        }
        try {
            NotificationManager nm =
                    (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm == null) {
                return;
            }
            NotificationChannel channel = new NotificationChannel(
                    CHANNEL_ID,
                    CHANNEL_NAME,
                    NotificationManager.IMPORTANCE_LOW
            );
            channel.setDescription(CHANNEL_DESC);
            channel.setShowBadge(false);
            channel.setSound(null, null);
            channel.enableVibration(false);
            channel.enableLights(false);
            nm.createNotificationChannel(channel);
        } catch (Throwable t) {
            Log.w(TAG, "Failed to create the editor keep-alive notification channel", t);
        }
    }

    private Notification buildNotification() {
        Notification.Builder builder = new Notification.Builder(this, CHANNEL_ID);
        int icon = android.R.drawable.stat_notify_sync;
        try {
            if (getApplicationInfo() != null && getApplicationInfo().icon != 0) {
                icon = getApplicationInfo().icon;
            }
        } catch (Throwable ignored) {
        }
        builder.setSmallIcon(icon)
                .setContentTitle(CHANNEL_NAME)
                .setContentText("Tap to return to the editor.")
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setCategory(Notification.CATEGORY_SERVICE)
                .setVisibility(Notification.VISIBILITY_PUBLIC);
        try {
            Intent launch = new Intent(this, RustudioActivity.class);
            launch.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
            int piFlags = PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE;
            PendingIntent pi = PendingIntent.getActivity(this, 0, launch, piFlags);
            if (pi != null) {
                builder.setContentIntent(pi);
            }
        } catch (Throwable ignored) {
        }
        return builder.build();
    }

    private void startForegroundSafe() {
        try {
            ensureNotificationChannel();
            Notification notification = buildNotification();
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(
                        NOTIFICATION_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
                );
            } else {
                startForeground(NOTIFICATION_ID, notification);
            }
        } catch (Throwable t) {
            Log.w(TAG, "Unable to promote EditorKeepAliveService to foreground", t);
        }
    }

    private void stopForegroundSafe() {
        try {
            stopForeground(STOP_FOREGROUND_REMOVE);
        } catch (Throwable ignored) {
        }
    }
}
