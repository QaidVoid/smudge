package dev.smudge.ads;

import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import com.google.android.libraries.ads.mobile.sdk.appopen.AppOpenAd;
import com.google.android.libraries.ads.mobile.sdk.appopen.AppOpenAdEventCallback;
import com.google.android.libraries.ads.mobile.sdk.common.Ad;
import com.google.android.libraries.ads.mobile.sdk.common.AdActivity;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.AdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.FullScreenContentError;
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;
import com.google.android.libraries.ads.mobile.sdk.interstitial.InterstitialAd;
import com.google.android.libraries.ads.mobile.sdk.interstitial.InterstitialAdEventCallback;
import com.google.android.libraries.ads.mobile.sdk.rewarded.OnUserEarnedRewardListener;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardItem;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardedAd;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardedAdEventCallback;
import com.google.android.libraries.ads.mobile.sdk.rewarded.ServerSideVerificationOptions;
import com.google.android.libraries.ads.mobile.sdk.rewardedinterstitial.RewardedInterstitialAd;
import com.google.android.libraries.ads.mobile.sdk.rewardedinterstitial.RewardedInterstitialAdEventCallback;
import dev.smudge.SmudgeReply;
import dev.smudge.SmudgeSender;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Iterator;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * The ads that load, wait or cover the app. Rust gives each a number, and decides when it loads and
 * when it shows.
 *
 * <p>The SDK for ads calls back on threads of its own. Everything else runs on the UI thread. What
 * an ad does goes to Rust as events, because those outlive an activity and an answer does not.
 */
final class FullScreen extends Lifecycle {
    static final int LOADED = 1;
    static final int NOT_LOADED = 2;
    private static final int OLD = 3;
    private static final int SHOWN = 4;
    private static final int CLOSED = 5;
    private static final int NOT_SHOWN = 6;

    /** Follows 7, which is the event of {@link Rewards}. The next one is of {@link Slot}. */
    private static final int RETURNED = 8;

    private static final long HOUR = 3600000;

    /** How long an ad may wait, in milliseconds, by the number that Rust gives the format. */
    private static final long[] LONGEST = {HOUR, HOUR, HOUR, 4 * HOUR};

    /** How long Google's library has to tell the end of an ad after it, in milliseconds. */
    private static final long GONE = 1000;

    /** What the ids of all of Google's test units start with. */
    private static final String TEST = "ca-app-pub-3940256099942544/";

    /** Google's test units, by the number that Rust gives the format. */
    private static final String[] TEST_UNITS = {
        TEST + "1033173712", TEST + "5224354917", TEST + "5354046379", TEST + "9257395921",
        TEST + "9214589741", TEST + "2247696110",
    };

    /** The number that Rust gives banners, which cover nothing. */
    private static final int BANNER = 4;

    /** The number that Rust gives native ads, whose looks come with each load. */
    private static final int NATIVE = 5;

    static final Handler THREAD = new Handler(Looper.getMainLooper());

    final Banners banners = new Banners(this);

    /** The ads that load or wait, by their numbers. One that still loads is null. */
    private final Map<Integer, Waiting> ads = new HashMap<>();

    /** Lets go of the ad that waits for the longest time, once it is too old. */
    private final Runnable timer = this::dropOld;

    /** The activity that the person can use now, or null. */
    private Activity front;

    /** The ad that covered the app last, or null. */
    private Watcher last;

    /** How often the app lost the attention of the person. */
    private int pauses;

    private final SmudgeSender sender;
    private final Rewards rewards;

    FullScreen(SmudgeSender sender, Rewards rewards) {
        this.sender = sender;
        this.rewards = rewards;
    }

    /**
     * Loads an ad. An app that is {@code real} gets ads of its own unit and refuses test units. Every
     * other app gets test ads, whatever unit it names.
     */
    void load(byte[] message, boolean real, SmudgeReply reply) {
        int format = message[0];
        int number = number(message, 1);
        int place = number(message, 5);
        int from = 9;
        if (format == NATIVE) {
            from = 13 + number(message, 9);
            banners.look(place, new Look(message, 13, from));
        }
        String unit = new String(message, from, message.length - from, StandardCharsets.US_ASCII);
        if (real && unit.startsWith(TEST)) {
            reply.failed("a release cannot use a test unit of Google, whose ads earn nothing");
            return;
        }
        String asked = real || unit.startsWith(TEST) ? unit : TEST_UNITS[format];
        if (format == BANNER || format == NATIVE) {
            banners.load(number, place, asked, reply);
            return;
        }
        AdRequest request = new AdRequest.Builder(asked).build();
        if (format == 0) {
            InterstitialAd.load(
                    request,
                    this.<InterstitialAd>keep(
                            number,
                            place,
                            unit,
                            LONGEST[format],
                            (ad, activity, watcher) -> {
                                ad.setAdEventCallback(watcher);
                                ad.show(activity);
                            }));
        } else if (format == 1) {
            RewardedAd.load(
                    request,
                    this.<RewardedAd>keep(
                            number,
                            place,
                            unit,
                            LONGEST[format],
                            (ad, activity, watcher) -> {
                                ad.setAdEventCallback(watcher);
                                if (watcher.options != null) {
                                    ad.setServerSideVerificationOptions(watcher.options);
                                }
                                ad.show(activity, watcher);
                            }));
        } else if (format == 3) {
            AppOpenAd.load(
                    request,
                    this.<AppOpenAd>keep(
                            number,
                            place,
                            unit,
                            LONGEST[format],
                            (ad, activity, watcher) -> {
                                ad.setAdEventCallback(watcher);
                                ad.show(activity);
                                banners.cover(true);
                            }));
        } else {
            RewardedInterstitialAd.load(
                    request,
                    this.<RewardedInterstitialAd>keep(
                            number,
                            place,
                            unit,
                            LONGEST[format],
                            (ad, activity, watcher) -> {
                                ad.setAdEventCallback(watcher);
                                if (watcher.options != null) {
                                    ad.setServerSideVerificationOptions(watcher.options);
                                }
                                ad.show(activity, watcher);
                            }));
        }
        ads.put(number, null);
        reply.ok(new byte[] {1});
    }

    /** Shows an ad on the activity that the person can use. */
    void show(byte[] message, SmudgeReply reply) {
        int number = number(message, 0);
        dropOld();
        Waiting waiting = ads.remove(number);
        if (waiting == null) {
            reply.failed("it was too old, or the app let go of it");
        } else if (front == null || front.isFinishing()) {
            waiting.ad.destroy();
            reply.failed("the app was not in front");
        } else {
            last =
                    new Watcher(
                            number,
                            waiting.place,
                            waiting.unit,
                            front.getTaskId(),
                            options(message));
            waiting.opener.open(front, last);
            reply.ok(new byte[] {1});
        }
    }

    /** Lets go of an ad that nobody will see. */
    void look(byte[] message) {
        banners.look(number(message, 0), new Look(message, 4, message.length));
    }

    void drop(byte[] message) {
        int number = number(message, 0);
        banners.drop(number);
        Waiting waiting = ads.remove(number);
        if (waiting != null) {
            waiting.ad.destroy();
        }
    }

    /** The person can use this activity now. */
    void resume(Activity activity) {
        front = activity;
        dropOld();
        endIfGone();
    }

    /**
     * Ends the last ad if none can cover the app for a while. Google's library does not tell the end
     * of an ad whose activity Android destroys, for example while the person uses another app.
     */
    private void endIfGone() {
        Watcher shown = last;
        int seen = pauses;
        if (shown != null && isGone(shown)) {
            THREAD.postDelayed(
                    () -> {
                        if (seen == pauses && isGone(shown)) {
                            shown.end();
                        }
                    },
                    GONE);
        }
    }

    /**
     * Whether an ad cannot cover the app now. It covers only the window that showed it. While the
     * person uses another window of the app, it is gone only when its own activity is, and Android
     * can make that one anew.
     */
    private boolean isGone(Watcher shown) {
        return front != null && (shown.task == front.getTaskId() || shown.isDestroyed);
    }

    /** The person left the app and is back. */
    void tellReturn() {
        tell(RETURNED, 0, "");
    }

    /** Something covers the app, such as an ad. */
    void pause() {
        front = null;
        pauses++;
    }

    @Override
    public void onActivityCreated(Activity activity, Bundle state) {
        if (activity instanceof AdActivity && last != null) {
            last.cover = activity;
            last.isDestroyed = false;
        }
    }

    @Override
    public void onActivityDestroyed(Activity activity) {
        if (last != null && last.cover == activity) {
            last.cover = null;
            last.isDestroyed = true;
            endIfGone();
        }
    }

    /** Lets go of the ads that waited for too long, and comes back for the next one. */
    private void dropOld() {
        long now = SystemClock.elapsedRealtime();
        long next = Long.MAX_VALUE;
        Iterator<Map.Entry<Integer, Waiting>> each = ads.entrySet().iterator();
        while (each.hasNext()) {
            Map.Entry<Integer, Waiting> entry = each.next();
            Waiting waiting = entry.getValue();
            if (waiting == null) {
                continue;
            }
            long left = waiting.since + waiting.longest - now;
            if (left <= 0) {
                waiting.ad.destroy();
                each.remove();
                tell(OLD, entry.getKey(), "");
            } else {
                next = Math.min(next, left);
            }
        }
        THREAD.removeCallbacks(timer);
        if (ads.values().stream().anyMatch(Objects::nonNull)) {
            THREAD.postDelayed(timer, next);
        }
    }

    /** Keeps what the SDK loads, unless Rust has let go of the number by then. */
    private <A extends Ad> AdLoadCallback<A> keep(
            int number, int place, String unit, long longest, Show<A> show) {
        return new AdLoadCallback<A>() {
            @Override
            public void onAdLoaded(A ad) {
                THREAD.post(
                        () -> {
                            if (!ads.containsKey(number)) {
                                ad.destroy();
                                return;
                            }
                            Opener opener =
                                    (activity, watcher) -> show.on(ad, activity, watcher);
                            ads.put(number, new Waiting(ad, place, unit, longest, opener));
                            dropOld();
                            tell(LOADED, number, "");
                        });
            }

            @Override
            public void onAdFailedToLoad(LoadAdError error) {
                THREAD.post(
                        () -> {
                            ads.remove(number);
                            tell(NOT_LOADED, number, error.getMessage());
                        });
            }
        };
    }

    void tell(int kind, int number, String reason) {
        byte[] text = String.valueOf(reason).getBytes(StandardCharsets.UTF_8);
        ByteBuffer message = ByteBuffer.allocate(text.length + 5).order(ByteOrder.LITTLE_ENDIAN);
        sender.event(message.put((byte) kind).putInt(number).put(text).array());
    }

    /**
     * Returns what Google tells the app's server, or null: an id of the person, which has its length
     * in front, and a text.
     */
    private static ServerSideVerificationOptions options(byte[] message) {
        if (message.length == 4) {
            return null;
        }
        int end = 8 + number(message, 4);
        return new ServerSideVerificationOptions(
                new String(message, 8, end - 8, StandardCharsets.UTF_8),
                new String(message, end, message.length - end, StandardCharsets.UTF_8));
    }

    private static int number(byte[] message, int at) {
        return ByteBuffer.wrap(message).order(ByteOrder.LITTLE_ENDIAN).getInt(at);
    }

    /** Shows an ad of one format, which each have their own method for it. */
    private interface Show<A> {
        void on(A ad, Activity activity, Watcher watcher);
    }

    /** Shows one ad. */
    private interface Opener {
        void open(Activity activity, Watcher watcher);
    }

    /** An ad that nobody has seen yet. */
    private static final class Waiting {
        private final Ad ad;
        private final int place;
        private final String unit;
        private final long longest;
        private final Opener opener;

        /** By a clock that also runs while the phone sleeps. */
        private final long since = SystemClock.elapsedRealtime();

        Waiting(Ad ad, int place, String unit, long longest, Opener opener) {
            this.ad = ad;
            this.place = place;
            this.unit = unit;
            this.longest = longest;
            this.opener = opener;
        }
    }

    /** Follows one ad that covers the app. */
    private final class Watcher
            implements InterstitialAdEventCallback,
                    RewardedAdEventCallback,
                    RewardedInterstitialAdEventCallback,
                    AppOpenAdEventCallback,
                    OnUserEarnedRewardListener {
        private final int number;
        private final int place;
        private final String unit;

        /** The window that the ad covers. */
        private final int task;

        /** What Google tells the app's server, or null. */
        private final ServerSideVerificationOptions options;

        /** The activity of the ad, while there is one. */
        private Activity cover;

        private boolean isDestroyed;

        private final AtomicBoolean paid = new AtomicBoolean();
        private final AtomicBoolean ended = new AtomicBoolean();
        private volatile boolean seen;

        Watcher(
                int number,
                int place,
                String unit,
                int task,
                ServerSideVerificationOptions options) {
            this.number = number;
            this.place = place;
            this.unit = unit;
            this.task = task;
            this.options = options;
        }

        @Override
        public void onAdShowedFullScreenContent() {
            seen = true;
            tell(SHOWN, number, "");
        }

        @Override
        public void onAdDismissedFullScreenContent() {
            end(CLOSED, "");
        }

        @Override
        public void onAdFailedToShowFullScreenContent(FullScreenContentError error) {
            end(NOT_SHOWN, error.getMessage());
        }

        /** Ends an ad that is gone, if nothing has told its end. */
        void end() {
            end(seen ? CLOSED : NOT_SHOWN, seen ? "" : "it did not open");
        }

        private void end(int kind, String reason) {
            if (!ended.getAndSet(true)) {
                THREAD.post(() -> banners.cover(false));
                tell(kind, number, reason);
            }
        }

        /** One ad gives one reward, and can give it before or after it closes. */
        @Override
        public void onUserEarnedReward(RewardItem reward) {
            if (!paid.getAndSet(true)) {
                rewards.save(place, unit, reward.getType(), reward.getAmount());
            }
        }
    }
}
