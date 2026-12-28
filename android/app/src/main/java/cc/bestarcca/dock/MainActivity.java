package cc.bestarcca.dock;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;
import android.view.WindowManager;

/**
 * 垫在看板下面，看板意外消失时重新打开它。
 *
 * 应用商店更新 WebView 或 Google Play 服务时，系统会直接关掉所有正在用它们的进程，
 * 电视就会退回桌面。所以看板放在单独的进程里，这个进程不碰 WebView，不会被一起关掉。
 * 看板一没了，系统就会露出这个界面，它再把看板打开。
 */
public class MainActivity extends Activity {
    private static final long MIN_INTERVAL_MS = 5_000;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable open = this::open;
    private long lastOpened = -MIN_INTERVAL_MS;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    // 在看板上按了返回键才是真的要退出
    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (result == RESULT_OK) finish();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (isFinishing()) return;
        // 万一一打开就出错，不要不停地重开
        long wait = lastOpened + MIN_INTERVAL_MS - SystemClock.elapsedRealtime();
        handler.postDelayed(open, Math.max(0, wait));
    }

    @Override
    protected void onPause() {
        handler.removeCallbacks(open);
        super.onPause();
    }

    private void open() {
        Log.i("BestarDock", "open board");
        lastOpened = SystemClock.elapsedRealtime();
        startActivityForResult(new Intent(this, BoardActivity.class), 0);
    }
}
