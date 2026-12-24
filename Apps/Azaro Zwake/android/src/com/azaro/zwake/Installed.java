package com.azaro.zwake;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.widget.Toast;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import org.json.JSONObject;

/**
 * Updates the app from the paired PC, and hears back from Android's installer.
 * A fake update cannot get in: Android only installs over the app when it is signed with the same key.
 */
public class Installed extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        int status = getIntent().getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            startActivity((Intent) getIntent().getParcelableExtra(Intent.EXTRA_INTENT));
        } else if (status != PackageInstaller.STATUS_SUCCESS) {
            Toast.makeText(this, "Update not installed", Toast.LENGTH_LONG).show();
        }
        finish();
    }

    private static InputStream get(Uri link, String path) throws Exception {
        URL url = new URL(link.getScheme() + "://" + link.getEncodedAuthority() + path);
        HttpURLConnection http = (HttpURLConnection) url.openConnection();
        http.setRequestProperty("Authorization", "Bearer " + link.getQueryParameter("token"));
        http.setConnectTimeout(5000);
        http.setReadTimeout(30000);
        return http.getInputStream();
    }

    /** Runs off the screen's thread. Silent when the PC can't be reached, the page says that itself */
    static void update(Context app, String paired) {
        try {
            Uri link = Uri.parse(paired);
            long newest;
            try (InputStream in = get(link, "/api/app")) {
                java.util.Scanner text = new java.util.Scanner(in, "UTF-8").useDelimiter("\\A");
                newest = new JSONObject(text.next()).getLong("version");
            }
            if (newest <= app.getPackageManager().getPackageInfo(app.getPackageName(), 0).versionCode) return;

            PackageInstaller installer = app.getPackageManager().getPackageInstaller();
            PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            params.setAppPackageName(app.getPackageName());
            if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
            int id = installer.createSession(params);
            try (PackageInstaller.Session session = installer.openSession(id)) {
                try (InputStream in = get(link, "/app.apk"); OutputStream out = session.openWrite("zwake", 0, -1)) {
                    byte[] part = new byte[65536];
                    for (int n; (n = in.read(part)) > 0; ) out.write(part, 0, n);
                    session.fsync(out);
                }
                int flags = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
                Intent back = new Intent(app, Installed.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                session.commit(PendingIntent.getActivity(app, id, back, flags).getIntentSender());
            } catch (Exception e) {
                installer.abandonSession(id);
                throw e;
            }
        } catch (Exception e) {
            Log.w("Zwake", "update check failed", e);
        }
    }
}
