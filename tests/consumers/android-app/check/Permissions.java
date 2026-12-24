package dev.smudge.consumer.check;

import android.Manifest;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.ActivityManager;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.provider.Settings;
import android.system.Os;
import android.util.Log;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.BufferedReader;
import java.io.FileReader;
import java.lang.reflect.Method;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.BooleanSupplier;
import java.util.regex.Pattern;

/**
 * Has the app ask for permissions and presses the buttons of the dialogs. It changes what the app
 * may do, so it refuses to run on a phone.
 *
 * <p>Android ends the process of an app that loses a permission, and this runs in that process. So
 * {@code run.sh} starts it three times: to ask, to leave answers behind for the next start, and to
 * read them there. Before the last one it takes a permission from the app while that runs.
 */
public final class Permissions extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final String ECHO = "dev.smudge.echo.Echo";
    private static final String AGAIN = "Denied { can_ask_again: true }";
    private static final String FOR_GOOD = "Denied { can_ask_again: false }";
    private static final String PLACE = "android.permission.ACCESS_COARSE_LOCATION";

    /** How long a person looks at a dialog at least, in milliseconds. */
    private static final int A_LOOK = 700;

    /** Within this time an answer counts as a refusal and not as a dialog that was dismissed. */
    private static final int IN_TIME = 400;

    private static final String[] ALLOW = {
        "permission_allow_foreground_only_button", "permission_allow_button"
    };
    private static final String[] SWITCH = {"switch_bar"};
    private static final String[] ONCE = {"permission_allow_one_time_button"};

    /** Android 10 shows both buttons at the second request, and the first one here is the last no. */
    private static final String[] DENY = {
        "permission_deny_and_dont_ask_again_button", "permission_deny_button"
    };

    private String part;
    private Activity activity;
    private List<String> seen;
    private Method tell;
    private UiAutomation hands;

    /** The activity that Android created last. */
    private volatile Activity newest;

    /** The same for each task, by its number. */
    private final Map<Integer, Activity> made = new ConcurrentHashMap<>();

    private String failure;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        part = arguments.getString("part", "asks");
        start();
    }

    @Override
    @SuppressWarnings("unchecked")
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        try {
            hands = getUiAutomation();
            if (!"1".equals(shell("getprop ro.boot.qemu"))
                    && !"1".equals(shell("getprop ro.kernel.qemu"))) {
                throw new IllegalStateException("a device that is no emulator");
            }
            AccessibilityServiceInfo info = hands.getServiceInfo();
            info.flags |=
                    AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS
                            | AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            hands.setServiceInfo(info);
            shell("am force-stop com.android.permissioncontroller");
            Os.setenv("SMUDGE_SCENE", "bridge", true);
            activity = startActivitySync(launch());
            Class<?> echo = getTargetContext().getClassLoader().loadClass(ECHO);
            seen = (List<String>) echo.getField("SEEN").get(null);
            tell = echo.getMethod("tell", String.class);
            await("the app", () -> activity.hasWindowFocus());
            switch (part) {
                case "once":
                    once();
                    break;
                case "after":
                    after();
                    break;
                default:
                    lacks();
                    two();
                    denies();
                    resets();
                    windows();
                    dropped();
                    changes();
                    returns();
                    notifications();
                    settings();
            }
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private Intent launch() {
        return getTargetContext()
                .getPackageManager()
                .getLaunchIntentForPackage(getTargetContext().getPackageName());
    }

    private void lacks() throws Exception {
        String since = shell("date +%s") + ".000";
        for (int time = 0; time < 2; time++) {
            tell("ask contacts");
            saw("a permission that the manifest lacks", "contacts got " + FOR_GOOD);
        }
        SystemClock.sleep(500);
        String log = shell("logcat -d -v brief -s smudge:E -T " + since);
        String line = "the line permissions = [\"android.permission.READ_CONTACTS\"]";
        int flags = getTargetContext().getApplicationInfo().flags;
        int times = (flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0 ? 2 : 1;
        int found = log.split(Pattern.quote(line), -1).length - 1;
        holds(found == times, "the log names the line " + found + " times");
        tell("ask blank");
        saw("a name that is none", "blank got " + FOR_GOOD);
    }

    private void two() throws Exception {
        tell("follow camera");
        saw("a permission that nobody asked for", "camera is " + AGAIN);
        tell("ask camera microphone camera");
        press("the first dialog", ALLOW);
        await("the first answer", () -> seen.contains("report camera got Granted"));
        dialog("the second dialog", DENY);
        runOnMainSync(
                () -> activity.requestPermissions(new String[] {Manifest.permission.CAMERA}, 1));
        saw(
                "the first permission has its answers before the second dialog",
                "camera got Granted",
                "camera got Granted",
                "camera is Granted");
        SystemClock.sleep(A_LOOK);
        seen.clear();
        shell("input keyevent KEYCODE_BACK");
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            saw("a dialog that the person dismisses", "microphone got Cancelled");
            focus();
            tell("ask microphone");
            press("the dialog after that", DENY);
            saw("a no after it", "microphone got " + AGAIN);
            focus();
            tell("ask microphone");
            dialog("the dialog after a no", DENY);
            SystemClock.sleep(A_LOOK);
            shell("input keyevent KEYCODE_BACK");
            saw("a dialog that the person dismisses after a no", "microphone got Cancelled");
        } else {
            saw("the back key leaves the dialog open");
            press("the dialog", DENY);
            saw("a denial", "microphone got " + AGAIN);
        }
        focus();
        tell("ask camera");
        saw("a permission that the app has", "camera got Granted");
        holds(activity.hasWindowFocus(), "no dialog came for it");
    }

    private void denies() throws Exception {
        tell("follow location");
        saw("the place", "location is " + AGAIN);
        for (String answer : new String[] {AGAIN, FOR_GOOD}) {
            tell("ask location");
            press("a dialog to deny", DENY);
            await("the denial", () -> seen.contains("report location got " + answer));
            focus();
            SystemClock.sleep(500);
            if (answer.equals(AGAIN)) {
                saw("a first denial", "location got " + answer);
            } else {
                saw("a last denial", "location got " + answer, "location is " + answer);
            }
        }
        tell("ask location");
        saw("a request after the last denial", "location got " + FOR_GOOD);
        focus();
    }

    /** Has Android forget the answers, as "Ask every time" in the settings does. */
    private void resets() throws Exception {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return;
        }
        seen.clear();
        leave();
        shell("pm clear-permission-flags " + own() + " " + PLACE + " user-set user-fixed");
        getTargetContext().startActivity(launch());
        focus();
        saw("a no that was taken back in the settings", "location is " + AGAIN);
        tell("ask location");
        press("the dialog comes again", DENY);
        saw("a first denial again", "location got " + AGAIN);
        focus();
    }

    /** Finishes the activity that asked, after another one has taken the app over. */
    private void windows() throws Exception {
        tell("ask microphone");
        dialog("a dialog of the first window", DENY);
        Activity first = activity;
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(launch().setFlags(flags));
        focus();
        SystemClock.sleep(300);
        boolean ended = reports().toString().contains("microphone");
        holds(!ended, "another window ends nothing: " + reports());
        seen.clear();
        runOnMainSync(first::finish);
        saw("the window that asked is gone", "microphone got Cancelled");
        tell("ask camera");
        saw("a request after that", "camera got Granted");
        shell("am force-stop com.android.permissioncontroller");
    }

    /** Notes the activity by its task, where the check looks for one that Android made anew. */
    @Override
    public void callActivityOnCreate(Activity created, Bundle state) {
        super.callActivityOnCreate(created, state);
        newest = created;
        made.put(created.getTaskId(), created);
    }

    /**
     * Makes the activity anew while its dialog is open and another activity shows beside it, and
     * then both of them. The answer still comes, and only once.
     */
    private void changes() throws Exception {
        int alone = activity.getTaskId();
        leave();
        Activity[] two =
                Screen.openTwo(activity.getComponentName(), this::shell, () -> newest);
        do {
            activity = two[0].hasWindowFocus() ? two[0] : two[1];
            SystemClock.sleep(3000);
        } while (!activity.hasWindowFocus());
        Activity other = activity == two[0] ? two[1] : two[0];
        int[] tasks = {two[0].getTaskId(), two[1].getTaskId()};
        int task = activity.getTaskId();
        tell("ask microphone");
        dialog("a dialog over one of two activities", ALLOW);
        Activity old = activity;
        runOnMainSync(old::recreate);
        await("a new activity", () -> made.get(task) != old);
        SystemClock.sleep(2000);
        saw("a new activity gives no answer");

        touch(other);
        SystemClock.sleep(2000);
        Activity left = made.get(task);
        runOnMainSync(left::recreate);
        await("another new activity", () -> made.get(task) != left);
        SystemClock.sleep(2000);
        saw("a new activity gives none while the person is in the other window");

        Activity second = made.get(task);
        try {
            Screen.remake(this, this::shell, true, List.of(second, made.get(other.getTaskId())));
            await("an activity with bold text", () -> made.get(task) != second);
            SystemClock.sleep(4000);
            saw("new activities give no answer");
            press("the dialog that stays", ALLOW);
            saw("the answer after new activities", "microphone got Granted");
        } finally {
            shell("settings delete secure font_weight_adjustment");
        }
        SystemClock.sleep(4000);
        for (int beside : tasks) {
            runOnMainSync(made.get(beside)::finish);
        }
        SystemClock.sleep(2000);
        getTargetContext().startActivity(launch());
        await("the first activity", () -> made.get(alone).hasWindowFocus());
        activity = made.get(alone);
    }

    /** Grants what was denied while the app is in the background. */
    /**
     * Android drops the hidden activity that asked, its task is closed, and the person goes on in
     * another window.
     */
    private void dropped() throws Exception {
        Activity stays = activity;
        leave();
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(launch().setFlags(flags));
        focus();
        tell("ask microphone");
        dialog("a dialog of the window that Android drops", DENY);
        Activity gone = activity;
        int task = gone.getTaskId();
        leave();
        for (int time = 0; time < 10 && !gone.isDestroyed(); time++) {
            runOnMainSync(() -> gone.releaseInstance());
            SystemClock.sleep(1000);
        }
        await("the end of the activity that asked", gone::isDestroyed);
        saw("an activity that can come back ends nothing");
        for (ActivityManager.AppTask one :
                getTargetContext().getSystemService(ActivityManager.class).getAppTasks()) {
            if (one.getTaskInfo().taskId == task) {
                one.finishAndRemoveTask();
            }
        }
        SystemClock.sleep(1000);
        activity = stays;
        getTargetContext().startActivity(launch());
        focus();
        saw("another window goes on without it", "microphone got Cancelled");
        tell("ask camera");
        saw("a request after that too", "camera got Granted");
        shell("am force-stop com.android.permissioncontroller");
    }

    private void returns() throws Exception {
        seen.clear();
        leave();
        shell("pm grant " + own() + " " + PLACE);
        getTargetContext().startActivity(launch());
        focus();
        saw("a change in the settings", "location is Granted");
    }

    private String own() {
        return getTargetContext().getPackageName();
    }

    /** Turns to a window that is beside another one, with a finger on its middle. */
    private void touch(Activity one) throws Exception {
        View shown = one.getWindow().getDecorView();
        int[] at = new int[2];
        shown.getLocationOnScreen(at);
        int x = at[0] + shown.getWidth() / 2;
        int y = at[1] + shown.getHeight() / 2;
        shell("input tap " + x + " " + y);
        await("the focus of the other window", one::hasWindowFocus);
    }

    private void leave() throws Exception {
        shell("input keyevent KEYCODE_HOME");
        await("the background", () -> !activity.hasWindowFocus());
        SystemClock.sleep(1500);
    }

    /** Presses the switch for the notifications of the app in the settings. */
    private void turnNotifications() throws Exception {
        activity.startActivity(
                new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                        .putExtra(Settings.EXTRA_APP_PACKAGE, own()));
        AccessibilityNodeInfo button = dialog("the switch for notifications", SWITCH);
        SystemClock.sleep(A_LOOK);
        button.performAction(AccessibilityNodeInfo.ACTION_CLICK);
        SystemClock.sleep(A_LOOK);
        shell("input keyevent KEYCODE_BACK");
        focus();
        SystemClock.sleep(A_LOOK);
    }

    private void notifications() throws Exception {
        boolean asks = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU;
        if (!asks) {
            turnNotifications();
            tell("ask notifications");
            saw("notifications that are blocked", "notifications got " + FOR_GOOD);
            holds(activity.hasWindowFocus(), "no dialog came for them");
            turnNotifications();
        }
        tell("ask notifications");
        if (asks) {
            press("the dialog for notifications", ALLOW);
        }
        saw("notifications", "notifications got Granted");
        focus();
    }

    private void settings() throws Exception {
        tell("settings");
        await(
                "the settings",
                () -> {
                    AccessibilityNodeInfo root = hands.getRootInActiveWindow();
                    return root != null && "com.android.settings".contentEquals(packageOf(root));
                });
        holds(true, "the settings show");
    }

    private static CharSequence packageOf(AccessibilityNodeInfo node) {
        CharSequence name = node.getPackageName();
        return name == null ? "" : name;
    }

    /** Denies one thing for good, and allows another only this time after a denial. */
    private void once() throws Exception {
        for (String answer : new String[] {AGAIN, FOR_GOOD}) {
            tell("ask location");
            press("a dialog to deny", DENY);
            await("the denial", () -> seen.contains("report location got " + answer));
            focus();
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return;
        }
        tell("ask microphone");
        press("a dialog to deny", DENY);
        saw("a denial before", "microphone got " + AGAIN);
        focus();
        tell("ask microphone");
        press("a dialog to allow once", ONCE);
        saw("only this time", "microphone got Granted");
    }

    /**
     * Asks for what Android refuses without a dialog. The first answer is late when the process of
     * the dialog has to start, and looks like a dialog that was dismissed. On a slow machine so can
     * the ones after it, until one is in time.
     */
    private void refused() throws Exception {
        for (int time = 0; time < 2; time++) {
            shell("am force-stop com.android.permissioncontroller");
            SystemClock.sleep(A_LOOK);
            refusal("cold");
            boolean known = false;
            for (int warm = 0; warm < 20 && !known; warm++) {
                known = refusal("warm");
            }
            holds(known, "a refusal is known as one");
        }
    }

    /** Returns whether the answer tells that Android refused, which an answer in time has to. */
    private boolean refusal(String process) throws Exception {
        long asked = SystemClock.uptimeMillis();
        tell("ask location");
        await("an answer", () -> reports().toString().contains("location got "));
        long took = SystemClock.uptimeMillis() - asked;
        boolean refused = reports().contains("location got " + FOR_GOOD);
        boolean dismissed = reports().contains("location got Cancelled");
        holds(
                refused || dismissed && took >= IN_TIME,
                "a refusal, " + process + " after " + took + " ms: " + reports());
        focus();
        return refused;
    }

    private void after() throws Exception {
        tell("follow camera");
        SystemClock.sleep(500);
        saw("what was taken from the app while it ran", "camera is " + AGAIN);
        tell("follow location");
        SystemClock.sleep(500);
        saw("a last denial before this start", "location is " + AGAIN);
        refused();
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return;
        }
        tell("follow microphone");
        SystemClock.sleep(500);
        saw("what was allowed once has ended, and not for good", "microphone is " + AGAIN);
        tell("ask microphone");
        dialog("the dialog comes again", ONCE);
    }

    private void tell(String command) throws Exception {
        seen.clear();
        tell.invoke(null, command);
    }

    private void focus() {
        await("the app without a dialog", () -> activity.hasWindowFocus());
    }

    private AccessibilityNodeInfo dialog(String what, String[] buttons) {
        AccessibilityNodeInfo[] found = new AccessibilityNodeInfo[1];
        await(
                what,
                () -> {
                    for (AccessibilityWindowInfo window : hands.getWindows()) {
                        AccessibilityNodeInfo root = window.getRoot();
                        if (found[0] == null && root != null) {
                            found[0] = find(root, buttons);
                        }
                    }
                    return found[0] != null;
                });
        Log.i(TAG, "ok " + what);
        return found[0];
    }

    /** Presses until the button is gone, because a dialog that still opens ignores it. */
    private void press(String what, String[] buttons) {
        AccessibilityNodeInfo button = dialog(what, buttons);
        for (int time = 0; time < 5 && button.refresh(); time++) {
            SystemClock.sleep(A_LOOK);
            button.performAction(AccessibilityNodeInfo.ACTION_CLICK);
            SystemClock.sleep(300);
        }
    }

    /** Returns the first of these buttons that shows. */
    private static AccessibilityNodeInfo find(AccessibilityNodeInfo root, String[] buttons) {
        for (String button : buttons) {
            AccessibilityNodeInfo found = find(root, button);
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    private static AccessibilityNodeInfo find(AccessibilityNodeInfo root, String button) {
        ArrayDeque<AccessibilityNodeInfo> nodes = new ArrayDeque<>();
        if (root != null) {
            nodes.add(root);
        }
        while (!nodes.isEmpty()) {
            AccessibilityNodeInfo node = nodes.remove();
            String name = node.getViewIdResourceName();
            if (name != null && name.endsWith(":id/" + button) && node.isVisibleToUser()) {
                return node;
            }
            for (int place = 0; place < node.getChildCount(); place++) {
                AccessibilityNodeInfo child = node.getChild(place);
                if (child != null) {
                    nodes.add(child);
                }
            }
        }
        return null;
    }

    /** Waits for exactly these reports of the app. */
    private void saw(String what, String... reports) {
        long until = SystemClock.uptimeMillis() + 60000;
        while (reports().size() < reports.length && SystemClock.uptimeMillis() < until) {
            SystemClock.sleep(20);
        }
        SystemClock.sleep(300);
        holds(reports().equals(List.of(reports)), what + ": " + reports());
    }

    private List<String> reports() {
        List<String> reports = new ArrayList<>();
        synchronized (seen) {
            for (String line : seen) {
                if (line.startsWith("report ")) {
                    reports.add(line.substring("report ".length()));
                }
            }
        }
        return reports;
    }

    private void await(String what, BooleanSupplier done) {
        long until = SystemClock.uptimeMillis() + 60000;
        while (!done.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > until) {
                throw new IllegalStateException("no " + what + ", but " + reports());
            }
            SystemClock.sleep(20);
        }
    }

    private void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }

    private String shell(String command) throws Exception {
        ParcelFileDescriptor output = hands.executeShellCommand(command);
        StringBuilder text = new StringBuilder();
        try (BufferedReader reader =
                new BufferedReader(new FileReader(output.getFileDescriptor()))) {
            for (String line = reader.readLine(); line != null; line = reader.readLine()) {
                text.append(line).append('\n');
            }
        }
        output.close();
        return text.toString().trim();
    }
}
