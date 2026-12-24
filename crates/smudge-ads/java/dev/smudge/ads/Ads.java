package dev.smudge.ads;

import android.app.Activity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.View;
import com.google.android.libraries.ads.mobile.sdk.MobileAds;
import com.google.android.libraries.ads.mobile.sdk.common.AgeRestrictedTreatment;
import com.google.android.libraries.ads.mobile.sdk.common.RequestConfiguration;
import com.google.android.libraries.ads.mobile.sdk.common.RequestConfiguration.MaxAdContentRating;
import com.google.android.libraries.ads.mobile.sdk.initialization.InitializationConfig;
import com.google.android.ump.ConsentDebugSettings;
import com.google.android.ump.ConsentInformation;
import com.google.android.ump.ConsentInformation.OnConsentInfoUpdateSuccessListener;
import com.google.android.ump.ConsentInformation.PrivacyOptionsRequirementStatus;
import com.google.android.ump.ConsentRequestParameters;
import com.google.android.ump.FormError;
import com.google.android.ump.UserMessagingPlatform;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;
import dev.smudge.SmudgeSender;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Asks for consent and starts the SDK for ads. Rust decides when, and this says what Google's
 * libraries answer. It is public only so that the bridge can create it.
 */
public final class Ads implements SmudgeHandler {
    /** Where the manifest has the app's id. */
    private static final String APP_ID = "com.google.android.gms.ads.APPLICATION_ID";

    /** Where the manifest says that the app may show real ads. */
    private static final String REAL = "dev.smudge.ads.REAL";

    private static final MaxAdContentRating[] RATINGS = {
        MaxAdContentRating.MAX_AD_CONTENT_RATING_UNSPECIFIED,
        MaxAdContentRating.MAX_AD_CONTENT_RATING_G,
        MaxAdContentRating.MAX_AD_CONTENT_RATING_PG,
        MaxAdContentRating.MAX_AD_CONTENT_RATING_T,
        MaxAdContentRating.MAX_AD_CONTENT_RATING_MA,
    };

    private static final Handler THREAD = new Handler(Looper.getMainLooper());

    /** The activity that the person can use now, or null. */
    private Activity front;

    /** Opens the form that waits for its activity to be in front, or null. */
    private Runnable waiting;

    /** The activity that a form is open on, or null. */
    private Activity covered;

    /** Grows when nothing that was asked for before may open or load anymore. */
    private int round;

    /** The ads that load, wait or cover the app. */
    private FullScreen ads;

    private Rewards rewards;

    private final Returns returns = new Returns();

    /** Whether the app has run before on this phone. */
    private boolean ranBefore;

    /** The bridge creates the one object of an app. */
    public Ads() {}

    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        if (ads == null) {
            rewards = new Rewards(activity.getNoBackupFilesDir(), sender);
            ads = new FullScreen(sender, rewards);
            activity.getApplication().registerActivityLifecycleCallbacks(ads);
            activity.getApplication().registerActivityLifecycleCallbacks(returns);
            ranBefore = !isFirstRun(activity);
        }
        returns.follow(activity);
    }

    @Override
    public void onResume(Activity activity) {
        front = activity;
        goOn();
        ads.resume(activity);
        if (returns.take()) {
            ads.tellReturn();
        }
    }

    @Override
    public void onPause(Activity activity) {
        front = null;
        ads.pause();
    }

    @Override
    public void onDestroy(Activity activity) {
        front = null;
        waiting = null;
        covered = null;
        round++;
    }

    @Override
    public View onCreateView(Activity activity, String name) {
        return ads.banners.create(activity, name);
    }

    @Override
    public void onDestroyView(Activity activity, String name, View view) {
        ads.banners.destroy(view);
    }

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        ConsentInformation consent = UserMessagingPlatform.getConsentInformation(activity);
        if (method.equals("stop")) {
            round++;
            goOn();
            reply.ok(new byte[0]);
        } else if (method.equals("log")) {
            Log.w("smudge", new String(message, StandardCharsets.UTF_8));
            reply.ok(new byte[0]);
        } else if (method.equals("consent")) {
            warn(activity, message);
            consent.requestConsentInfoUpdate(
                    activity,
                    question(activity, message),
                    ask(activity, consent, reply),
                    error -> answer(consent, error, reply));
        } else if (method.equals("options")) {
            open(
                    activity,
                    round,
                    consent,
                    reply,
                    () -> showOptions(activity, message, consent, reply));
        } else if (method.equals("ran before")) {
            reply.ok(new byte[] {(byte) (ranBefore ? 1 : 0)});
        } else if (method.equals("drop")) {
            ads.drop(message);
            reply.ok(new byte[0]);
        } else if (method.equals("look")) {
            ads.look(message);
            reply.ok(new byte[0]);
        } else if (method.equals("rewards")) {
            rewards.send(new String(message, StandardCharsets.UTF_8));
            reply.ok(new byte[0]);
        } else if (method.equals("paid")) {
            rewards.delete(new String(message, StandardCharsets.UTF_8));
            reply.ok(new byte[0]);
        } else {
            int asked = round;
            THREAD.post(
                    () -> {
                        if (asked != round) {
                            reply.failed("the app gets no ads anymore");
                            return;
                        }
                        try {
                            request(activity, method, message, consent, reply);
                        } catch (RuntimeException | LinkageError error) {
                            reply.failed("Google's library threw " + error.getClass().getName());
                        }
                    });
        }
    }

    /**
     * Does what needs the consent, and so every method that loads or shows an ad. Only here does the
     * SDK for ads get anything to do, and only while Google's own library allows it.
     *
     * <p>It runs one turn after the call. A call to stop that the app made in the same turn has come
     * by then, so an app that turns out to be for children loads and shows nothing anymore.
     */
    private void request(
            Activity activity,
            String method,
            byte[] message,
            ConsentInformation consent,
            SmudgeReply reply) {
        if (!consent.canRequestAds()) {
            answer(consent, null, reply);
        } else if (method.equals("initialize")) {
            Context context = activity.getApplicationContext();
            new Thread(() -> initialize(context, message, reply), "smudge-ads").start();
        } else if (method.equals("load")) {
            ads.load(message, entries(activity).getBoolean(REAL), reply);
        } else if (method.equals("show") && (covered != null || waiting != null)) {
            reply.failed("a form for consent is open");
        } else if (method.equals("show")) {
            ads.show(message, reply);
        } else {
            reply.failed("there is no method " + method);
        }
    }

    /**
     * Loads the form if the person has something to decide. Google's own method for this shows it on
     * the activity that asked, also when that one is gone or behind another by then.
     */
    private OnConsentInfoUpdateSuccessListener ask(
            Activity activity, ConsentInformation consent, SmudgeReply reply) {
        int asked = round;
        return () -> {
            if (asked != round || consent.canRequestAds()) {
                answer(consent, null, reply);
                return;
            }
            UserMessagingPlatform.loadConsentForm(
                    activity,
                    form ->
                            open(
                                    activity,
                                    asked,
                                    consent,
                                    reply,
                                    () ->
                                            form.show(
                                                    activity,
                                                    error -> {
                                                        closed(activity);
                                                        answer(consent, error, reply);
                                                    })),
                    error -> answer(consent, error, reply));
        };
    }

    /** Opens a form on its activity, as soon as that is in front and if nothing stopped it. */
    private void open(
            Activity activity,
            int asked,
            ConsentInformation consent,
            SmudgeReply reply,
            Runnable form) {
        if (asked != round) {
            answer(consent, null, reply);
        } else if (front == activity && !activity.isFinishing()) {
            covered = activity;
            form.run();
        } else {
            waiting = () -> open(activity, asked, consent, reply, form);
        }
    }

    /** A form that was open on this activity is closed. */
    private void closed(Activity activity) {
        if (covered == activity) {
            covered = null;
        }
    }

    private void goOn() {
        Runnable next = waiting;
        waiting = null;
        if (next != null) {
            next.run();
        }
    }

    /** After an error, the consent may be another one, so Google's library looks it up first. */
    private void showOptions(
            Activity activity, byte[] message, ConsentInformation consent, SmudgeReply reply) {
        UserMessagingPlatform.showPrivacyOptionsForm(
                activity,
                error -> {
                    closed(activity);
                    if (error == null) {
                        answer(consent, null, reply);
                    } else {
                        consent.requestConsentInfoUpdate(
                                activity,
                                question(activity, message),
                                () -> answer(consent, error, reply),
                                unused -> answer(consent, error, reply));
                    }
                });
    }

    /** Reminds the developer of a release that has the settings for trying ads out. */
    private static void warn(Context context, byte[] message) {
        if ((message.length > 3 || message[2] != 0) && entries(context).getBoolean(REAL)) {
            Log.w(
                    "smudge",
                    "this release names test devices or uses test_in_eea. That changes nothing for"
                            + " other people, and it belongs into a release only while you try it");
        }
    }

    /** Leaves a file behind, in a folder that no backup brings to another phone. */
    private static boolean isFirstRun(Context context) {
        try {
            return new File(context.getNoBackupFilesDir(), "smudge-ads-ran").createNewFile();
        } catch (IOException error) {
            Log.w("smudge", "this run counts as the first one, because " + error);
            return true;
        }
    }

    /** The entries of the app's manifest. */
    private static Bundle entries(Context context) {
        try {
            return context.getPackageManager()
                    .getApplicationInfo(context.getPackageName(), PackageManager.GET_META_DATA)
                    .metaData;
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
    }

    private static ConsentRequestParameters question(Context context, byte[] message) {
        ConsentDebugSettings.Builder test = new ConsentDebugSettings.Builder(context);
        for (String device : devices(message)) {
            test.addTestDeviceHashedId(device);
        }
        if (message[2] != 0) {
            test.setDebugGeography(ConsentDebugSettings.DebugGeography.DEBUG_GEOGRAPHY_EEA);
        }
        return new ConsentRequestParameters.Builder()
                .setConsentDebugSettings(test.build())
                .build();
    }

    /**
     * Tells whether the app can ask for ads, whether the person can change that, and what went
     * wrong. The first byte of every answer means the same, and is 1 after any other success.
     */
    private static void answer(ConsentInformation consent, FormError error, SmudgeReply reply) {
        boolean changes =
                consent.getPrivacyOptionsRequirementStatus()
                        == PrivacyOptionsRequirementStatus.REQUIRED;
        String reason = error == null ? "" : error.getMessage();
        byte[] text = String.valueOf(reason).getBytes(StandardCharsets.UTF_8);
        byte[] message = new byte[text.length + 2];
        message[0] = (byte) (consent.canRequestAds() ? 1 : 0);
        message[1] = (byte) (changes ? 1 : 0);
        System.arraycopy(text, 0, message, 2, text.length);
        reply.ok(message);
    }

    /** Runs on a thread of its own, because Google's SDK reads files here. */
    private static void initialize(Context context, byte[] message, SmudgeReply reply) {
        try {
            RequestConfiguration requests =
                    new RequestConfiguration.Builder()
                            .setAgeRestrictedTreatment(
                                    message[0] == 1
                                            ? AgeRestrictedTreatment.TEEN
                                            : AgeRestrictedTreatment.UNSPECIFIED)
                            .setMaxAdContentRating(RATINGS[message[1]])
                            .setTestDeviceIds(devices(message))
                            .build();
            if (MobileAds.isInitialized()) {
                MobileAds.setRequestConfiguration(requests);
            } else {
                String app = entries(context).getString(APP_ID);
                MobileAds.initialize(
                        context,
                        new InitializationConfig.Builder(app)
                                .setRequestConfiguration(requests)
                                .build());
            }
            reply.ok(new byte[] {1});
        } catch (RuntimeException | LinkageError error) {
            reply.failed("the SDK for ads did not start: " + error);
        }
    }

    /** The ids of the test devices, which have 32 letters each. */
    private static List<String> devices(byte[] message) {
        List<String> devices = new ArrayList<>();
        for (int at = 3; at < message.length; at += 32) {
            devices.add(new String(message, at, 32, StandardCharsets.US_ASCII));
        }
        return devices;
    }
}
