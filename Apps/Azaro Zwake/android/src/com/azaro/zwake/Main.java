package com.azaro.zwake;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.DownloadManager;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.view.WindowInsets;
import android.webkit.*;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.Toast;

/** The page Zwake serves, in its own window, with the pairing link remembered */
public class Main extends Activity {
    private static final int PICK = 1;
    private static final int ZWAKE = 7750;
    private WebView web;
    private ValueCallback<Uri[]> picking;
    private AlertDialog asking;
    private long checked;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        web = new WebView(this);
        FrameLayout frame = new FrameLayout(this);
        frame.setBackgroundColor(0xff0c0c0e);
        frame.addView(web);
        // Android 15 draws apps under the system bars and the keyboard, so make room for them
        if (Build.VERSION.SDK_INT >= 30) {
            frame.setOnApplyWindowInsetsListener((view, insets) -> {
                android.graphics.Insets room = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.ime() | WindowInsets.Type.displayCutout());
                view.setPadding(room.left, room.top, room.right, room.bottom);
                return WindowInsets.CONSUMED;
            });
        } else {
            frame.setFitsSystemWindows(true);
        }
        setContentView(frame);
        web.getSettings().setJavaScriptEnabled(true);
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                // only the paired PC is ever shown in here, whichever tab's port it is
                return !String.valueOf(request.getUrl().getHost()).equals(Uri.parse(link()).getHost());
            }

            @Override
            public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
                if (!request.isForMainFrame()) return;
                // Zwake is closed: the paired link (Zwake Code) may still be up
                if (request.getUrl().getPort() == ZWAKE && !String.valueOf(request.getUrl()).equals(link())) web.loadUrl(link());
                else ask("Cannot reach Zwake. Is the PC on, /remote lan running and Tailscale on?");
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> done, FileChooserParams params) {
                if (picking != null) picking.onReceiveValue(null);
                picking = done;
                startActivityForResult(params.createIntent(), PICK);
                return true;
            }
        });
        web.setDownloadListener((url, agent, disposition, type, length) -> {
            // the link names the file, Android's own guess turns it into file.bin
            String given = Uri.parse(url).getQueryParameter("name");
            String name = given != null ? given.replaceAll("[\\\\/:*?\"<>|]", "_") : URLUtil.guessFileName(url, disposition, type);
            // the right type, or tapping the download opens nothing
            String kind = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substring(name.lastIndexOf('.') + 1).toLowerCase(java.util.Locale.ROOT));
            DownloadManager.Request request = new DownloadManager.Request(Uri.parse(url))
                    .addRequestHeader("Cookie", CookieManager.getInstance().getCookie(url))
                    .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED);
            if (kind != null) request.setMimeType(kind);
            // before Android 10 the shared Downloads folder needs a permission, the app's own does not
            if (Build.VERSION.SDK_INT >= 29) request.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name);
            else request.setDestinationInExternalFilesDir(this, Environment.DIRECTORY_DOWNLOADS, name);
            getSystemService(DownloadManager.class).enqueue(request);
            Toast.makeText(this, "Downloading " + name, Toast.LENGTH_SHORT).show();
        });
        if (link().isEmpty()) ask("Paste the link that /remote lan shows on the PC");
        else web.loadUrl(zwake(link()));
    }

    @Override
    protected void onResume() {
        super.onResume();
        // spaced out, so saying no to an update does not ask again right away
        if (link().isEmpty() || System.currentTimeMillis() - checked < 10 * 60 * 1000) return;
        checked = System.currentTimeMillis();
        String link = link();
        // either app can hand out the update, whichever is open
        new Thread(() -> {
            Installed.update(getApplicationContext(), link);
            Installed.update(getApplicationContext(), zwake(link));
        }).start();
    }

    /** The same pairing on the Zwake window's port, the tab the app opens on */
    private static String zwake(String link) {
        Uri at = Uri.parse(link);
        return at.buildUpon().encodedAuthority(at.getHost() + ":" + ZWAKE).build().toString();
    }

    private String link() {
        return getPreferences(MODE_PRIVATE).getString("link", "");
    }

    private void ask(String message) {
        if (asking != null && asking.isShowing()) return;
        EditText box = new EditText(this);
        box.setText(link());
        box.setSingleLine();
        asking = new AlertDialog.Builder(this)
                .setTitle("Azaro Zwake")
                .setMessage(message)
                .setView(box)
                .setPositiveButton("Connect", (d, which) -> {
                    String typed = box.getText().toString().trim();
                    if (!typed.startsWith("http://") || !typed.contains("token=")) {
                        box.post(() -> ask("That is not a Zwake link, it starts with http:// and has token="));
                        return;
                    }
                    getPreferences(MODE_PRIVATE).edit().putString("link", typed).apply();
                    web.loadUrl(zwake(typed));
                    checked = 0;
                    onResume();
                })
                .show();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != PICK || picking == null) return;
        picking.onReceiveValue(WebChromeClient.FileChooserParams.parseResult(result, data));
        picking = null;
    }
}
