package cc.bestarcca.dock;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.net.http.SslError;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.SslErrorHandler;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.TextView;

/**
 * 全屏显示网页版看板。看板自己负责实时更新和断线重连，
 * 这里只管网页打不开的时候：提示原因，并一直重试到打开为止。
 */
public class BoardActivity extends Activity {
    private static final String TAG = "BestarDock";
    private static final String HOST = "dock.bestarcca.cc";
    private static final String BOARD = "https://" + HOST + "/";

    private static final long LOAD_TIMEOUT_MS = 30_000;
    private static final long MAX_RETRY_MS = 30_000;

    private static final String CONNECTING = "正在连接看板…\nConnecting to the dock board…";
    private static final String OFFLINE = "连不上看板，正在自动重试。请检查网络\n"
            + "Can't reach the dock board, retrying. Please check the network";
    private static final String BAD_CLOCK = "安全连接失败，正在自动重试。请检查设备的日期和时间\n"
            + "Secure connection failed, retrying. Please check the device's date and time";
    private static final String TOO_OLD = "系统自带的浏览器组件太旧，显示不了看板。\n"
            + "请在应用商店更新 Android System WebView\n"
            + "This device's web component is too old to show the board.\n"
            + "Please update Android System WebView in the app store";

    // 看板用到了 CSS 网格；脚本没有加载到，或者被别的登录页顶替，都算没打开
    private static final String CHECK_PAGE = "(function () {"
            + "if (!window.CSS || !CSS.supports('display', 'grid')) return 'old';"
            + "return window.Dock && document.getElementById('grid') ? 'ok' : 'broken';"
            + "})()";

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable load = this::load;
    private final Runnable timeout = () -> fail(OFFLINE);

    private FrameLayout root;
    private TextView message;
    private WebView web;
    private boolean failed;
    private int failures;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        // 正常退出只有按返回键这一种，其他情况 MainActivity 会重新打开看板
        setResult(RESULT_OK);

        root = new FrameLayout(this);
        message = new TextView(this);
        message.setBackgroundColor(getResources().getColor(R.color.ink));
        message.setTextColor(Color.WHITE);
        message.setTextSize(28);
        message.setLineSpacing(0, 1.4f);
        message.setGravity(Gravity.CENTER);
        int padding = (int) (32 * getResources().getDisplayMetrics().density);
        message.setPadding(padding, padding, padding, padding);
        root.addView(message);
        setContentView(root);

        say(CONNECTING);
        createWebView();
        load();
    }

    @SuppressLint("SetJavaScriptEnabled")
    private void createWebView() {
        web = new WebView(this);
        web.setBackgroundColor(getResources().getColor(R.color.ink));
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        // 字号由看板按屏幕大小决定，不跟随系统的字体设置
        settings.setTextZoom(100);
        // 只用来看：长按不选中文字，遥控器选中时也不出现高亮框
        web.setOnLongClickListener(view -> true);
        web.setHapticFeedbackEnabled(false);
        if (Build.VERSION.SDK_INT >= 26) web.setDefaultFocusHighlightEnabled(false);
        web.setWebViewClient(new BoardClient());
        root.addView(web, 0);
    }

    private void load() {
        handler.removeCallbacks(load);
        web.loadUrl(BOARD);
        waitForPage();
    }

    private void waitForPage() {
        failed = false;
        handler.removeCallbacks(timeout);
        handler.postDelayed(timeout, LOAD_TIMEOUT_MS);
    }

    private void fail(String reason) {
        // 同一次加载可能报告多个错误，只处理第一个
        if (failed) return;
        failed = true;
        failures += 1;
        Log.w(TAG, "failed " + failures);
        handler.removeCallbacks(timeout);
        web.stopLoading();
        say(reason);
        handler.removeCallbacks(load);
        handler.postDelayed(load, Math.min(MAX_RETRY_MS, 2000L * failures));
    }

    private void checkPage() {
        WebView checked = web;
        checked.evaluateJavascript(CHECK_PAGE, result -> {
            if (failed || checked != web) return;
            if ("\"broken\"".equals(result)) {
                fail(OFFLINE);
                return;
            }
            handler.removeCallbacks(timeout);
            failures = 0;
            if ("\"ok\"".equals(result)) {
                Log.i(TAG, "ready");
                message.setVisibility(View.GONE);
            } else {
                Log.w(TAG, "webview too old");
                say(TOO_OLD);
            }
        });
    }

    private void say(String text) {
        message.setText(text);
        message.setVisibility(View.VISIBLE);
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) hideSystemBars();
    }

    // 新的接口要 Android 11 才有，旧接口在所有版本上都还能用
    @SuppressWarnings("deprecation")
    private void hideSystemBars() {
        getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                | View.SYSTEM_UI_FLAG_FULLSCREEN
                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }

    @Override
    protected void onStart() {
        super.onStart();
        web.onResume();
    }

    @Override
    protected void onStop() {
        web.onPause();
        super.onStop();
    }

    @Override
    protected void onDestroy() {
        handler.removeCallbacksAndMessages(null);
        root.removeView(web);
        web.destroy();
        super.onDestroy();
    }

    private class BoardClient extends WebViewClient {
        @Override
        public void onPageStarted(WebView view, String url, Bitmap icon) {
            // 网站更新后看板会自己刷新，那时也要重新计时
            if (!failed) waitForPage();
        }

        @Override
        public void onPageFinished(WebView view, String url) {
            if (!failed) checkPage();
        }

        // 新版系统也会转到这个方法，而且只在主页面出错时才调用
        @Override
        @SuppressWarnings("deprecation")
        public void onReceivedError(WebView view, int code, String description, String url) {
            fail(OFFLINE);
        }

        @Override
        public void onReceivedHttpError(WebView view, WebResourceRequest request, WebResourceResponse response) {
            if (request.isForMainFrame()) fail(OFFLINE);
        }

        @Override
        public void onReceivedSslError(WebView view, SslErrorHandler ssl, SslError error) {
            ssl.cancel();
            fail(BAD_CLOCK);
        }

        @Override
        @SuppressWarnings("deprecation")
        public boolean shouldOverrideUrlLoading(WebView view, String url) {
            return !HOST.equals(Uri.parse(url).getHost());
        }

        // 内存不足时系统会关掉网页进程，重新建一个
        @Override
        public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
            if (view != web) return true;
            Log.w(TAG, "renderer gone");
            root.removeView(web);
            web.destroy();
            createWebView();
            failed = false;
            fail(CONNECTING);
            return true;
        }
    }
}
