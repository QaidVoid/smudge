package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.IntentFilter;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.PersistableBundle;
import android.os.PowerManager;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.KeyEvent;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import java.io.BufferedReader;
import java.io.FileReader;
import java.lang.reflect.Method;
import java.util.function.BooleanSupplier;

/**
 * Copies and pastes with the scene of {@code src/services.rs}, opens links, plays effects for a
 * finger and lets the screen go off. It writes to the clipboard and changes settings, so it refuses
 * to run on a phone.
 */
public final class Services extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final String TIMEOUT = "system screen_off_timeout";
    private static final String STAY_ON = "global stay_on_while_plugged_in";

    /** How long the screen stays on without a touch, the shortest time that Android accepts. */
    private static final int OFF = 10_000;

    private Activity activity;
    private ClipboardManager clipboard;
    private String failure;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        try {
            if (!emulator()) {
                throw new IllegalStateException("a device that is no emulator");
            }
            Os.setenv("SMUDGE_SCENE", "services", true);
            clipboard = getTargetContext().getSystemService(ClipboardManager.class);
            open();
            texts();
            focus();
            links();
            effects();
            screen();
            leave();
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private boolean emulator() throws Exception {
        return "1".equals(shell("getprop ro.boot.qemu"))
                || "1".equals(shell("getprop ro.kernel.qemu"));
    }

    private void open() {
        activity =
                startActivitySync(
                        getTargetContext()
                                .getPackageManager()
                                .getLaunchIntentForPackage(getTargetContext().getPackageName()));
        await("the focus", activity::hasWindowFocus);
    }

    private void texts() throws Exception {
        expect("false", ask("removed"), "a text that nobody cut");
        press(KeyEvent.KEYCODE_CUT, 0);
        expect("cut", "the cut key");
        expect("true", ask("removed"), "a text that the clipboard has is removed");
        for (String text : new String[] {"plain", "a\n\u00e9 \ud83e\udde1 \u0000 end"}) {
            expect("pasted " + text, ask(text), "a paste of " + text.length() + " units");
        }
        expect("pasted a\ufffdb", ask("a\ud83eb"), "a paste with half of a character");
        clipboard.setPrimaryClip(ClipData.newPlainText(null, "x"));
        press(KeyEvent.KEYCODE_C, KeyEvent.META_CTRL_ON);
        expect("text to paste: true", "a clipboard with text");
        ClipData.Item address = new ClipData.Item(Uri.parse("content://nothing/there"));
        for (String type : new String[] {"image/png", "text/plain"}) {
            clipboard.setPrimaryClip(new ClipData(null, new String[] {type}, address));
            press(KeyEvent.KEYCODE_PASTE, 0);
            holds(address(), "nothing is pasted from an address of " + type);
        }
        clipboard.setPrimaryClip(new ClipData(null, new String[] {"image/png"}, address));
        SystemClock.sleep(500);
        press(KeyEvent.KEYCODE_COPY, 0);
        expect("text to paste: false", "a clipboard with a picture");
        clipboard.setPrimaryClip(texts("one", "", "two"));
        press(KeyEvent.KEYCODE_PASTE, 0);
        expect("pasted one\n\ntwo", "a clip of three texts, one of them empty");
        expect("pasted ", ask(""), "an empty text");

        expect("hidden", ask("secret hidden"), "a secret");
        PersistableBundle extras = clipboard.getPrimaryClipDescription().getExtras();
        holds(
                extras != null && extras.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE),
                "the secret is marked");
        int longest = 256 * 1024;
        holds(ask("repeat " + longest).length() == longest, "the longest text arrives");
        expect("too long", ask("repeat " + (longest + 1)), "a longer text");
    }

    private static ClipData texts(String first, String... others) {
        ClipData clip = ClipData.newPlainText(null, first);
        for (String text : others) {
            clip.addItem(new ClipData.Item(text));
        }
        return clip;
    }

    /** Whether the clipboard still holds the address, so the app has not answered. */
    private boolean address() {
        return clipboard.getPrimaryClip().getItemAt(0).getUri() != null;
    }

    /** Android hides the clipboard from the app while the notifications have the focus. */
    private void focus() throws Exception {
        clipboard.setPrimaryClip(ClipData.newPlainText(null, "later 3"));
        press(KeyEvent.KEYCODE_PASTE, 0);
        shell("cmd statusbar expand-notifications");
        try {
            await("the lost focus", () -> !activity.hasWindowFocus());
            SystemClock.sleep(5000);
        } finally {
            shell("cmd statusbar collapse");
        }
        await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(500);
        expect("later: false", "a clipboard that the app cannot see");
        press(KeyEvent.KEYCODE_COPY, 0);
        expect("text to paste: true", "a clipboard that the app sees again");
    }

    private void links() throws Exception {
        IntentFilter filter = new IntentFilter(Intent.ACTION_VIEW);
        filter.addCategory(Intent.CATEGORY_BROWSABLE);
        filter.addDataScheme("https");
        ActivityMonitor browser = addMonitor(filter, null, true);
        expect("Ok(())", ask("open HTTPS://example.com/a?b=c#d"), "a link");
        holds(browser.getHits() == 1, "the link left the app once");
        int links = 5000;
        clipboard.setPrimaryClip(ClipData.newPlainText(null, "chain " + links));
        sendKeySync(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_PASTE));
        holds(browser.getHits() <= links, "the app does other work between the links");
        sendKeySync(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_PASTE));
        await("the chain of links", () -> browser.getHits() == links + 1);
        waitForIdleSync();
        expect("the chain ends", "links that the answers open");
        removeMonitor(browser);
        int longest = 256 * 1024;
        expect("Err(NoApp)", ask("mail " + longest), "the longest link");
        expect("Err(Unavailable)", ask("mail " + (longest + 1)), "a longer link");
        expect("Err(NoApp)", ask("open mailto:nobody@example.com"), "a link that no app takes");
        expect("Err(Scheme)", ask("open file:///sdcard"), "a link into the device");
        holds(activity.hasWindowFocus(), "the app is still in front");
    }

    /** The finger feels each effect, and nothing once the person wants none. */
    private void effects() throws Exception {
        boolean named = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R;
        Class<?> library =
                Class.forName("dev.smudge.Services", true, getTargetContext().getClassLoader());
        Method effect = library.getDeclaredMethod("effect", int.class);
        effect.setAccessible(true);
        for (int[] pair :
                new int[][] {{14, 4}, {15, 0}, {16, named ? 16 : 1}, {17, named ? 17 : 0}}) {
            Object number = effect.invoke(null, pair[0]);
            holds(number.equals(pair[1]), "Android's number for the effect " + pair[0]);
        }
        Effects effects = new Effects(this);
        String[] settings = {"system haptic_feedback_enabled", "system haptic_feedback_intensity"};
        String[] own = new String[2];
        for (int at = 0; at < 2; at++) {
            own[at] = shell("settings get " + settings[at]);
        }
        try {
            for (boolean wants : new boolean[] {true, false}) {
                if (!wants) {
                    for (String setting : settings) {
                        shell("settings put " + setting + " 0");
                    }
                }
                String end = wants ? " finished" : " ignored_for_settings";
                String[] calls = {"tick", "confirm", "reject"};
                String[] numbers = {"4", "16", "17"};
                for (int at = 0; at < 3; at++) {
                    expect("done", ask("feel " + calls[at]), "the app goes on after the effect");
                    String what = " feels " + calls[at] + " while the person wants it: " + wants;
                    holds(effects.are(numbers[at] + end), "a finger" + what);
                }
            }
        } finally {
            for (int at = 0; at < 2; at++) {
                restore(settings[at], own[at]);
            }
        }
    }

    private void screen() throws Exception {
        PowerManager power = getTargetContext().getSystemService(PowerManager.class);
        String timeout = shell("settings get " + TIMEOUT);
        String stayOn = shell("settings get " + STAY_ON);
        try {
            shell("settings put " + TIMEOUT + " " + OFF);
            shell("settings put " + STAY_ON + " 0");
            Window window = activity.getWindow();
            int flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
            runOnMainSync(() -> window.addFlags(flag));
            expect("done", ask("screen off"), "a page that needs no screen");
            holds((window.getAttributes().flags & flag) != 0, "the flag of another part stays");
            runOnMainSync(() -> window.clearFlags(flag));
            expect("done", ask("screen on"), "a page that keeps the screen on");
            await("a window that keeps the screen on", this::keepsOn);
            ActivityMonitor monitor = addMonitor(activity.getClass().getName(), null, false);
            runOnMainSync(activity::recreate);
            activity = waitForMonitorWithTimeout(monitor, 60000);
            removeMonitor(monitor);
            await("the new activity", () -> activity.hasWindowFocus());
            await("a new activity that keeps the screen on", this::keepsOn);
            SystemClock.sleep(2 * OFF);
            holds(power.isInteractive(), "the screen is on after its time");
            expect("done", ask("screen off"), "a page that lets the screen go off");
            await("a window that lets the screen go off", () -> !keepsOn());
            await("the dark screen", () -> !power.isInteractive());
            holds(true, "the screen went off");
        } finally {
            restore(TIMEOUT, timeout);
            restore(STAY_ON, stayOn);
            shell("input keyevent KEYCODE_WAKEUP");
        }
    }

    private void restore(String setting, String own) throws Exception {
        boolean unset = own == null || own.equals("null");
        shell("settings " + (unset ? "delete " + setting : "put " + setting + " " + own));
    }

    /** The app copies a text after its activity is gone, which must not replace a newer one. */
    private void leave() throws Exception {
        await("the focus", activity::hasWindowFocus);
        String app = getTargetContext().getPackageName() + "/dev.smudge.SmudgeActivity";
        for (String newer : new String[] {null, "newer"}) {
            clipboard.setPrimaryClip(ClipData.newPlainText(null, "leave 3"));
            press(KeyEvent.KEYCODE_PASTE, 0);
            shell("input keyevent KEYCODE_HOME");
            await("the background", () -> !activity.hasWindowFocus());
            await("the end", () -> activity.releaseInstance() || activity.isDestroyed());
            await("the destroyed activity", activity::isDestroyed);
            SystemClock.sleep(4000);
            if (newer != null) {
                clipboard.setPrimaryClip(ClipData.newPlainText(null, newer));
            }
            ActivityMonitor monitor = addMonitor(activity.getClass().getName(), null, false);
            shell("am start -n " + app);
            activity = waitForMonitorWithTimeout(monitor, 60000);
            removeMonitor(monitor);
            await("the return", () -> activity.hasWindowFocus());
            SystemClock.sleep(500);
            if (newer == null) {
                expect("left", "a text that an app without an activity copied");
            } else {
                expect(newer, "a text that was copied after that one");
            }
        }
    }

    private boolean keepsOn() {
        ViewGroup content = activity.findViewById(android.R.id.content);
        return content.getChildAt(0).getKeepScreenOn();
    }

    /** Runs a command to its end, and returns its first line or null. */
    private String shell(String command) throws Exception {
        ParcelFileDescriptor out = getUiAutomation().executeShellCommand(command);
        try (BufferedReader lines = new BufferedReader(new FileReader(out.getFileDescriptor()))) {
            return lines.readLine();
        } finally {
            out.close();
        }
    }

    /** Pastes {@code text}, and returns what the app copied then. */
    private String ask(String text) throws Exception {
        clipboard.setPrimaryClip(ClipData.newPlainText(null, text));
        press(KeyEvent.KEYCODE_V, KeyEvent.META_CTRL_ON);
        return answer();
    }

    private void press(int key, int meta) {
        long now = SystemClock.uptimeMillis();
        for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            sendKeySync(new KeyEvent(now, now, action, key, 0, meta));
        }
        waitForIdleSync();
    }

    private String answer() {
        return String.valueOf(clipboard.getPrimaryClip().getItemAt(0).getText());
    }

    private void await(String what, BooleanSupplier reached) {
        long end = SystemClock.uptimeMillis() + 60000;
        while (!reached.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) {
                throw new IllegalStateException("waiting for " + what);
            }
            SystemClock.sleep(50);
        }
    }

    private void expect(String wanted, String what) {
        expect(wanted, answer(), what);
    }

    private void expect(String wanted, String found, String what) {
        holds(wanted.equals(found), what);
        if (!wanted.equals(found)) {
            Log.i(TAG, "found " + found.length() + " units, not " + wanted.length());
        }
    }

    private void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}
