package dev.smudge;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.ComponentName;
import android.content.Context;
import android.os.Bundle;
import android.os.Handler;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.Log;
import com.google.android.libraries.ads.mobile.sdk.MobileAds;
import com.google.android.libraries.ads.mobile.sdk.common.AdActivity;
import com.google.android.libraries.ads.mobile.sdk.common.FakeAd;
import com.google.android.libraries.ads.mobile.sdk.common.FullScreenContentError;
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardItem;
import com.google.android.ump.FormError;
import com.google.android.ump.UserMessagingPlatform;
import com.google.android.ump.UserMessagingPlatform.OnConsentFormLoadSuccessListener;
import dev.smudge.ads.Ads;
import java.io.File;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Objects;
import java.util.concurrent.TimeUnit;

/** Runs the handler of the crate, and answers for Google's libraries. */
final class AdsTest {
    private static final byte[] PLAIN = new byte[3];

    /** A unit of nobody, which never leaves this test. */
    private static final String UNIT = "ca-app-pub-1/2";

    /** The number of the place that every ad here is for. */
    private static final int PLACE = 77;

    private static final String TEST = "ca-app-pub-3940256099942544/";

    private final UserMessagingPlatform google = UserMessagingPlatform.GOOGLE;
    private final Ads ads = new Ads();
    private final Activity first = new Activity();
    private final SmudgeSender sender = new SmudgeSender();

    private AdsTest() {
        google.allowed = false;
        google.updated = null;
        google.loaded = null;
        google.shownOn = null;
        google.dismissed = null;
        MobileAds.starts = 0;
        MobileAds.broken = null;
        Log.LINES.clear();
        Handler.SOON.clear();
        Handler.LATER.clear();
        FakeAd.ASKED.clear();
        first.getApplication().followers.clear();
        ads.onCreate(first, sender);
        ads.onResume(first);
    }

    /** Takes an empty folder for the rewards. */
    public static void main(String[] args) throws Exception {
        Context.folder = new File(args[0]);
        new AdsTest().theFormOpensAndItsAnswerCounts();
        new AdsTest().nobodyIsAskedWhoAnsweredBefore();
        new AdsTest().aFormWaitsUntilItsActivityIsInFront();
        new AdsTest().aFormNeverOpensOnAnActivityThatWent();
        new AdsTest().aLateFormOfTheOldActivityTakesNoPlace();
        new AdsTest().aFormNeverOpensOnAnActivityThatFinishes();
        new AdsTest().aStopKeepsTheFormShut();
        new AdsTest().aFormThatFailsSaysWhatGoogleKnowsAfterwards();
        new AdsTest().withoutTheAnswerOfAPersonNothingReachesTheSdk();
        new AdsTest().anSdkThatDoesNotFitIsAReason();
        new AdsTest().theLogHasReasonsAndTestDevicesOfARelease();
        new AdsTest().onlyAReleaseAsksForAdsOfItsOwnUnit();
        new AdsTest().withoutConsentNoAdLoadsOrShows();
        new AdsTest().aStopReachesWhatWasAskedForInTheSameTurn();
        new AdsTest().noAdOpensOverAForm();
        new AdsTest().anAdThatIsLetGoOfInTheSameTurnDoesNotOpen();
        new AdsTest().aLibraryThatThrowsIsAReason();
        new AdsTest().anAdShowsInFrontAndTellsHowItWent();
        new AdsTest().anAdThatAndroidEndsIsOverOnceTheAppIsBack();
        new AdsTest().anotherWindowEndsNoAdThatIsStillThere();
        new AdsTest().anAdThatNobodyWantsIsDestroyed();
        new AdsTest().anAdIsTooOldAfterAnHour();
        new AdsTest().oneTimerWaitsForTheOldestAd();
        new AdsTest().aRewardIsOnTheDiskBeforeAnybodyHearsOfIt();
        new AdsTest().aRewardWaitsOnTheDiskUntilItIsPaid();
        new AdsTest().aRewardFromAnEndedProcessCountsIfItIsWhole();
        new AdsTest().aRewardThatCannotBeReadNowStays();
        new AdsTest().aRewardWithoutAPlaceIsLostAfterAMonth();
        new AdsTest().onlyARealReturnToTheAppCounts();
        new AdsTest().aTaskThatGoesEndsNoApp();
        new AdsTest().anActivityThatIsGoneIsLetGoOf();
        new AdsTest().aReturnCountsAlsoOnANewActivity();
        new AdsTest().anAdForAReturnWaitsForFourHours();
        new AdsTest().onlyTheFirstRunOnAPhoneIsTheFirst();
        System.out.println("ADS_OK");
    }

    private SmudgeReply call(Activity activity, String method, byte[] message) {
        SmudgeReply reply = new SmudgeReply();
        ads.onCall(activity, method, message, reply);
        turn();
        return reply;
    }

    private void theFormOpensAndItsAnswerCounts() {
        SmudgeReply reply = call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        google.loaded.onConsentFormLoadSuccess(google.form());
        same(first, google.shownOn);
        same(null, reply.now());
        google.allowed = true;
        google.dismissed.onConsentFormDismissed(null);
        same("ok 1 1", reply.now());
    }

    private void nobodyIsAskedWhoAnsweredBefore() {
        google.allowed = true;
        SmudgeReply reply = call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        same("ok 1 1", reply.now());
        same(null, google.loaded);
        reply = call(first, "consent", PLAIN);
        google.notUpdated.onConsentInfoUpdateFailure(new FormError(2, "no network"));
        same("ok 1 1 no network", reply.now());
    }

    private void aFormWaitsUntilItsActivityIsInFront() {
        call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        ads.onPause(first);
        google.loaded.onConsentFormLoadSuccess(google.form());
        same(null, google.shownOn);
        ads.onResume(first);
        same(first, google.shownOn);
        google.shownOn = null;
        ads.onPause(first);
        ads.onResume(first);
        same(null, google.shownOn);
    }

    private void aFormNeverOpensOnAnActivityThatWent() {
        call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        ads.onPause(first);
        ads.onDestroy(first);
        Activity next = new Activity();
        ads.onCreate(next, sender);
        ads.onResume(next);
        google.loaded.onConsentFormLoadSuccess(google.form());
        same(null, google.shownOn);
        call(next, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        google.loaded.onConsentFormLoadSuccess(google.form());
        same(next, google.shownOn);
    }

    private void aLateFormOfTheOldActivityTakesNoPlace() {
        call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        OnConsentFormLoadSuccessListener late = google.loaded;
        ads.onPause(first);
        ads.onDestroy(first);
        Activity next = new Activity();
        ads.onCreate(next, sender);
        call(next, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        google.loaded.onConsentFormLoadSuccess(google.form());
        late.onConsentFormLoadSuccess(google.form());
        ads.onResume(next);
        same(next, google.shownOn);
    }

    private void aFormNeverOpensOnAnActivityThatFinishes() {
        call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        first.finishing = true;
        google.loaded.onConsentFormLoadSuccess(google.form());
        same(null, google.shownOn);
    }

    private void aStopKeepsTheFormShut() {
        SmudgeReply reply = call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        same("ok", call(first, "stop", new byte[0]).now());
        google.loaded.onConsentFormLoadSuccess(google.form());
        same(null, google.shownOn);
        same("ok 0 1", reply.now());

        reply = call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        ads.onPause(first);
        google.loaded.onConsentFormLoadSuccess(google.form());
        call(first, "stop", new byte[0]);
        same("ok 0 1", reply.now());
        ads.onResume(first);
        same(null, google.shownOn);

        google.loaded = null;
        reply = call(first, "consent", PLAIN);
        call(first, "stop", new byte[0]);
        google.updated.onConsentInfoUpdateSuccess();
        same(null, google.loaded);
        same("ok 0 1", reply.now());
    }

    private void aFormThatFailsSaysWhatGoogleKnowsAfterwards() {
        google.allowed = true;
        SmudgeReply reply = call(first, "options", PLAIN);
        google.dismissed.onConsentFormDismissed(new FormError(3, "no form"));
        same(null, reply.now());
        google.allowed = false;
        google.updated.onConsentInfoUpdateSuccess();
        same("ok 0 1 no form", reply.now());

        reply = call(first, "options", PLAIN);
        google.dismissed.onConsentFormDismissed(new FormError(3, "no form"));
        google.notUpdated.onConsentInfoUpdateFailure(new FormError(2, "no network"));
        same("ok 0 1 no form", reply.now());
    }

    private void withoutTheAnswerOfAPersonNothingReachesTheSdk() throws InterruptedException {
        same("ok 0 1", call(first, "initialize", PLAIN).later());
        same("ok 0 1", call(first, "load an ad", PLAIN).later());
        same(0, MobileAds.starts);
        google.allowed = true;
        same("ok 1", call(first, "initialize", PLAIN).later());
        same(1, MobileAds.starts);
        google.allowed = false;
        same("ok 0 1", call(first, "load an ad", PLAIN).later());
    }

    private void anSdkThatDoesNotFitIsAReason() throws InterruptedException {
        google.allowed = true;
        MobileAds.broken = new NoSuchMethodError("okio");
        String answer = call(first, "initialize", PLAIN).later();
        same(true, answer != null && answer.contains("okio"));
    }

    private void theLogHasReasonsAndTestDevicesOfARelease() {
        byte[] device = new byte[35];
        byte[] geography = {0, 0, 1};
        for (boolean real : new boolean[] {false, true}) {
            Bundle.real = real;
            for (byte[] message : new byte[][] {PLAIN, device, geography}) {
                Log.LINES.clear();
                call(first, "consent", message);
                same(real && message != PLAIN ? 1 : 0, Log.LINES.size());
            }
        }
        Bundle.real = false;
        Log.LINES.clear();
        call(first, "log", new byte[] {'n', 'o'});
        same("[no]", Log.LINES.toString());
    }

    private static byte[] load(int format, int number, String unit) {
        byte[] name = unit.getBytes();
        return ByteBuffer.allocate(9 + name.length)
                .order(ByteOrder.LITTLE_ENDIAN)
                .put((byte) format)
                .putInt(number)
                .putInt(PLACE)
                .put(name)
                .array();
    }

    private static byte[] number(int number) {
        return ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(number).array();
    }

    /** Runs what was posted, as the UI thread does. */
    private static void turn() {
        for (Runnable next = Handler.SOON.poll(); next != null; next = Handler.SOON.poll()) {
            next.run();
        }
    }

    /** The next event about an ad: its kind, its number and its text. */
    private String event() throws InterruptedException {
        turn();
        byte[] event = sender.next();
        if (event == null) {
            return null;
        }
        ByteBuffer message = ByteBuffer.wrap(event).order(ByteOrder.LITTLE_ENDIAN);
        String text = message.get() + " " + message.getInt();
        return (text + " " + new String(event, 5, event.length - 5)).trim();
    }

    /** Loads an ad and returns it, once Rust has heard of it. */
    private FakeAd loaded(int format, int number) throws InterruptedException {
        google.allowed = true;
        same("ok 1", call(first, "load", load(format, number, UNIT)).now());
        FakeAd ad = new FakeAd();
        FakeAd.loading.onAdLoaded(ad);
        same(false, sender.hasNext());
        same("1 " + number, event());
        return ad;
    }

    private void onlyAReleaseAsksForAdsOfItsOwnUnit() {
        google.allowed = true;
        for (int format = 0; format < 4; format++) {
            same("ok 1", call(first, "load", load(format, 1, UNIT)).now());
        }
        String[] tests = {
            "interstitial " + TEST + "1033173712",
            "rewarded " + TEST + "5224354917",
            "rewarded interstitial " + TEST + "5354046379",
            "app open " + TEST + "9257395921",
        };
        same(Arrays.asList(tests), FakeAd.ASKED);

        FakeAd.ASKED.clear();
        Bundle.real = true;
        same("ok 1", call(first, "load", load(0, 1, UNIT)).now());
        same("[interstitial " + UNIT + "]", FakeAd.ASKED.toString());
        String refused = call(first, "load", load(0, 2, TEST + "1033173712")).now();
        same(true, refused.startsWith("failed"));
        same(1, FakeAd.ASKED.size());
        Bundle.real = false;
    }

    private void withoutConsentNoAdLoadsOrShows() throws InterruptedException {
        same("ok 0 1", call(first, "load", load(0, 1, UNIT)).now());
        same(0, FakeAd.ASKED.size());
        FakeAd ad = loaded(0, 2);
        google.allowed = false;
        same("ok 0 1", call(first, "show", number(2)).now());
        same(null, ad.shownOn);
    }

    private void aStopReachesWhatWasAskedForInTheSameTurn() throws InterruptedException {
        FakeAd ad = loaded(0, 1);
        FakeAd.ASKED.clear();
        MobileAds.starts = 0;
        SmudgeReply[] replies = {new SmudgeReply(), new SmudgeReply(), new SmudgeReply()};
        ads.onCall(first, "show", number(1), replies[0]);
        ads.onCall(first, "load", load(0, 2, UNIT), replies[1]);
        ads.onCall(first, "initialize", PLAIN, replies[2]);
        call(first, "stop", new byte[0]);
        for (SmudgeReply reply : replies) {
            same("failed the app gets no ads anymore", reply.now());
        }
        same(null, ad.shownOn);
        same(0, FakeAd.ASKED.size());
        same(0, MobileAds.starts);
        same("ok 1", call(first, "load", load(0, 3, UNIT)).now());
    }

    private void noAdOpensOverAForm() throws InterruptedException {
        for (int format = 0; format < 4; format++) {
            FakeAd ad = loaded(format, 1);
            SmudgeReply show = new SmudgeReply();
            ads.onCall(first, "show", number(1), show);
            call(first, "options", PLAIN);
            same("failed a form for consent is open", show.now());
            same("failed a form for consent is open", call(first, "show", number(1)).now());
            google.dismissed.onConsentFormDismissed(null);
            same("ok 1", call(first, "show", number(1)).now());
            same(first, ad.shownOn);
        }

        FakeAd ad = loaded(0, 2);
        ads.onPause(first);
        call(first, "options", PLAIN);
        same("failed a form for consent is open", call(first, "show", number(2)).now());
        ads.onDestroy(first);
        ads.onResume(first);
        same("ok 1", call(first, "show", number(2)).now());

        ad = loaded(0, 3);
        call(first, "options", PLAIN);
        ads.onPause(first);
        ads.onDestroy(first);
        ads.onResume(first);
        same("ok 1", call(first, "show", number(3)).now());

        google.allowed = false;
        call(first, "consent", PLAIN);
        google.updated.onConsentInfoUpdateSuccess();
        google.loaded.onConsentFormLoadSuccess(google.form());
        google.allowed = true;
        ad = loaded(0, 4);
        same("failed a form for consent is open", call(first, "show", number(4)).now());
        google.dismissed.onConsentFormDismissed(null);
        same("ok 1", call(first, "show", number(4)).now());
    }

    private void anAdThatIsLetGoOfInTheSameTurnDoesNotOpen() throws InterruptedException {
        FakeAd ad = loaded(3, 1);
        SmudgeReply show = new SmudgeReply();
        ads.onCall(first, "show", number(1), show);
        call(first, "drop", number(1));
        same("failed it was too old, or the app let go of it", show.now());
        same(null, ad.shownOn);
        same(true, ad.destroyed);
    }

    private void aLibraryThatThrowsIsAReason() {
        google.allowed = true;
        FakeAd.broken = new NoSuchMethodError("okio");
        String answer = call(first, "load", load(0, 1, UNIT)).now();
        FakeAd.broken = null;
        same("failed Google's library threw java.lang.NoSuchMethodError", answer);
    }

    private void anAdShowsInFrontAndTellsHowItWent() throws InterruptedException {
        FakeAd ad = loaded(0, 1);
        same("ok 1", call(first, "show", number(1)).now());
        same(first, ad.shownOn);
        ad.watcher.onAdShowedFullScreenContent();
        same("4 1", event());
        ads.onPause(first);
        ads.onDestroy(first);
        ad.watcher.onAdDismissedFullScreenContent();
        same("5 1", event());

        ads.onResume(first);
        ad = loaded(1, 2);
        call(first, "show", number(2));
        ad.watcher.onAdFailedToShowFullScreenContent(new FullScreenContentError("no window"));
        same("6 2 no window", event());

        ad = loaded(2, 3);
        ads.onPause(first);
        same("failed the app was not in front", call(first, "show", number(3)).now());
        same(null, ad.shownOn);
        same(true, ad.destroyed);
        same(null, event());

        ads.onResume(first);
        ad = loaded(0, 4);
        first.finishing = true;
        same("failed the app was not in front", call(first, "show", number(4)).now());
        same(null, ad.shownOn);
    }

    /** Google's library says nothing when Android destroys the activity of an ad. */
    private void anAdThatAndroidEndsIsOverOnceTheAppIsBack() throws InterruptedException {
        FakeAd ad = loaded(0, 1);
        call(first, "show", number(1));
        ad.watcher.onAdShowedFullScreenContent();
        same("4 1", event());
        ads.onPause(first);
        ads.onDestroy(first);
        Activity next = new Activity();
        ads.onCreate(next, sender);
        ads.onResume(next);
        Handler.pass(500);
        ads.onPause(next);
        Handler.pass(10000);
        same(null, event());
        ads.onResume(next);
        Handler.pass(999);
        same(null, event());
        Handler.pass(1);
        same("5 1", event());
        ad.watcher.onAdDismissedFullScreenContent();
        same(null, event());

        ad = loaded(0, 4);
        same("ok 1", call(next, "show", number(4)).now());
        same(next, ad.shownOn);
        ad.watcher.onAdDismissedFullScreenContent();
        same("5 4", event());

        loaded(0, 2);
        call(next, "show", number(2));
        ads.onPause(next);
        ads.onResume(next);
        Handler.pass(1000);
        same("6 2 it did not open", event());

        ad = loaded(0, 3);
        call(next, "show", number(3));
        ad.watcher.onAdShowedFullScreenContent();
        ads.onPause(next);
        ads.onResume(next);
        ad.watcher.onAdDismissedFullScreenContent();
        Handler.pass(1000);
        same("4 3", event());
        same("5 3", event());
        same(null, event());
    }

    /** Tells what follows the activities of the app that an ad has opened its own. */
    private AdActivity cover() {
        AdActivity cover = new AdActivity();
        first.getApplication().followers.forEach(each -> each.onActivityCreated(cover, null));
        return cover;
    }

    private void destroy(Activity activity) {
        first.getApplication().followers.forEach(each -> each.onActivityDestroyed(activity));
    }

    private void anotherWindowEndsNoAdThatIsStillThere() throws InterruptedException {
        FakeAd ad = loaded(0, 1);
        call(first, "show", number(1));
        ad.watcher.onAdShowedFullScreenContent();
        same("4 1", event());
        AdActivity cover = cover();
        ads.onPause(first);
        ads.onDestroy(first);
        Activity other = new Activity();
        other.task = 2;
        ads.onCreate(other, sender);
        ads.onResume(other);
        Handler.pass(999);
        destroy(cover);
        Handler.pass(1);
        cover = cover();
        Handler.pass(60000);
        destroy(first);
        Handler.pass(60000);
        same(null, event());

        destroy(cover);
        Handler.pass(500);
        cover = cover();
        Handler.pass(60000);
        same(null, event());

        destroy(cover);
        Handler.pass(999);
        same(null, event());
        Handler.pass(1);
        same("5 1", event());

        ad = loaded(0, 2);
        call(other, "show", number(2));
        ad.watcher.onAdShowedFullScreenContent();
        same("4 2", event());
        cover = cover();
        ads.onPause(other);
        destroy(cover);
        cover = cover();
        ads.onDestroy(other);
        ads.onResume(first);
        Handler.pass(60000);
        same(null, event());
        ads.onPause(first);
        destroy(cover);
        Handler.pass(60000);
        same(null, event());
        ads.onResume(first);
        Handler.pass(1000);
        same("5 2", event());
    }

    private void anAdThatNobodyWantsIsDestroyed() throws InterruptedException {
        FakeAd ad = loaded(0, 1);
        call(first, "drop", number(1));
        same(true, ad.destroyed);

        call(first, "load", load(0, 2, UNIT));
        call(first, "drop", number(2));
        ad = new FakeAd();
        FakeAd.loading.onAdLoaded(ad);
        same(null, event());
        same(true, ad.destroyed);

        call(first, "load", load(0, 3, UNIT));
        FakeAd.loading.onAdFailedToLoad(new LoadAdError("no ad"));
        same("2 3 no ad", event());
    }

    private void anAdIsTooOldAfterAnHour() throws InterruptedException {
        long hour = TimeUnit.HOURS.toMillis(1);
        FakeAd ad = loaded(0, 1);
        SystemClock.now += hour - 1;
        ads.onResume(first);
        same(null, event());
        SystemClock.now++;
        ads.onResume(first);
        same("3 1", event());
        same(true, ad.destroyed);

        ad = loaded(0, 2);
        SystemClock.now += hour;
        same("failed it was too old, or the app let go of it", call(first, "show", number(2)).now());
        same("3 2", event());
        same(null, ad.shownOn);

        ad = loaded(0, 3);
        Handler.pass(hour - 1);
        same(null, event());
        Handler.pass(1);
        same("3 3", event());
    }

    private void oneTimerWaitsForTheOldestAd() throws InterruptedException {
        long minute = TimeUnit.MINUTES.toMillis(1);
        Handler.pass(minute);
        loaded(0, 1);
        Handler.pass(10 * minute);
        loaded(0, 2);
        Handler.pass(10 * minute);
        loaded(0, 3);
        same(1, Handler.LATER.size());
        call(first, "drop", number(1));
        Handler.pass(50 * minute - 1);
        same(null, event());
        Handler.pass(1);
        same("3 2", event());
        Handler.pass(10 * minute - 1);
        same(null, event());
        Handler.pass(1);
        same("3 3", event());
        same(0, Handler.LATER.size());
    }

    /** Stops the activity while {@code top} is on top of it. */
    private void leave(ComponentName top, boolean screenIsOn) {
        ActivityManager.top = top;
        PowerManager.on = screenIsOn;
        ads.onPause(first);
        first.getApplication().stop(first);
    }

    private void onlyARealReturnToTheAppCounts() throws InterruptedException {
        ads.onPause(first);
        ads.onResume(first);
        same(null, event());

        leave(ComponentName.OTHER, true);
        ads.onResume(first);
        same(null, event());

        leave(ComponentName.APP, false);
        ads.onResume(first);
        same(null, event());

        first.changing = true;
        leave(ComponentName.APP, true);
        ads.onResume(first);
        same(null, event());
        first.changing = false;

        first.getApplication().stop(new Activity());
        ads.onResume(first);
        same(null, event());

        leave(ComponentName.APP, true);
        same(null, event());
        ads.onResume(first);
        same("8 0", event());
        ads.onPause(first);
        ads.onResume(first);
        same(null, event());
    }

    private void aTaskThatGoesEndsNoApp() throws InterruptedException {
        ActivityManager.gone = 1;
        leave(ComponentName.APP, true);
        ads.onResume(first);
        same(null, event());

        ActivityManager.gone = 6;
        leave(ComponentName.APP, true);
        ads.onResume(first);
        same("8 0", event());
        ActivityManager.gone = 0;
    }

    private void anActivityThatIsGoneIsLetGoOf() throws InterruptedException {
        leave(ComponentName.APP, true);
        first.getApplication().destroy(first);
        ads.onResume(first);
        same("8 0", event());
        leave(ComponentName.APP, true);
        ads.onResume(first);
        same(null, event());
    }

    private void aReturnCountsAlsoOnANewActivity() throws InterruptedException {
        leave(ComponentName.APP, true);
        ads.onDestroy(first);
        Activity next = new Activity();
        ads.onCreate(next, sender);
        ads.onResume(next);
        same("8 0", event());
    }

    private void anAdForAReturnWaitsForFourHours() throws InterruptedException {
        long hours = TimeUnit.HOURS.toMillis(4);
        FakeAd ad = loaded(3, 1);
        SystemClock.now += hours - 1;
        ads.onResume(first);
        same(null, event());
        SystemClock.now++;
        ads.onResume(first);
        same("3 1", event());
        same(true, ad.destroyed);
        ad = loaded(3, 2);
        same("ok 1", call(first, "show", number(2)).now());
        same(first, ad.shownOn);
    }

    private void onlyTheFirstRunOnAPhoneIsTheFirst() {
        same("ok 1", call(first, "ran before", new byte[0]).now());
        new File(Context.folder, "smudge-ads-ran").delete();
        AdsTest firstRun = new AdsTest();
        firstRun.ads.onDestroy(first);
        firstRun.ads.onCreate(first, sender);
        same("ok 0", firstRun.call(first, "ran before", new byte[0]).now());
        same("ok 1", new AdsTest().call(first, "ran before", new byte[0]).now());
    }

    /** Has a person earn a reward, twice as Google's library could say it. */
    private void earn(int number) throws InterruptedException {
        FakeAd ad = loaded(1, number);
        call(first, "show", number(number));
        RewardItem coins =
                new RewardItem() {
                    @Override
                    public String getType() {
                        return "coins";
                    }

                    @Override
                    public int getAmount() {
                        return 10;
                    }
                };
        ad.watcher.onAdDismissedFullScreenContent();
        same("5 " + number, event());
        ad.rewarded.onUserEarnedReward(coins);
        same(true, sender.hasNext());
        ad.rewarded.onUserEarnedReward(coins);
    }

    /** The id of the reward that comes next, or null. */
    private String reward() throws InterruptedException {
        return reward(0);
    }

    private String reward(int place) throws InterruptedException {
        byte[] event = sender.next();
        if (event == null) {
            return null;
        }
        same("7 10", event[0] + " " + event[1]);
        same(place, ByteBuffer.wrap(event).order(ByteOrder.LITTLE_ENDIAN).getInt(5));
        String rest = (char) UNIT.length() + UNIT + "\5\0coins";
        same(rest, new String(event, 45, event.length - 45));
        return new String(event, 9, 36);
    }

    private static File folder() {
        return new File(Context.folder, "smudge-ads-rewards");
    }

    private void aRewardIsOnTheDiskBeforeAnybodyHearsOfIt() throws InterruptedException {
        String[] found = new String[1];
        sender.watcher =
                message -> {
                    if (message[0] == 7) {
                        found[0] = String.join(" ", folder().list());
                    }
                };
        earn(1);
        String id = reward(PLACE);
        same(id, found[0]);
        call(first, "paid", id.getBytes());
        call(first, "rewards", UNIT.getBytes());
        same(null, reward());
    }

    /** A process can end at any time while it writes a file. */
    private void aRewardFromAnEndedProcessCountsIfItIsWhole() throws Exception {
        earn(1);
        String id = reward(PLACE);
        File file = new File(folder(), id);
        File part = new File(folder(), id + ".new");
        byte[] whole = Files.readAllBytes(file.toPath());
        same(true, file.renameTo(part));
        for (int length = 0; length < whole.length; length++) {
            Files.write(new File(folder(), length + ".new").toPath(), Arrays.copyOf(whole, length));
        }
        byte[] ones = new byte[whole.length];
        Arrays.fill(ones, (byte) -1);
        Files.write(new File(folder(), "ones").toPath(), ones);
        ones[0] = 7;
        Files.write(new File(folder(), "more").toPath(), ones);
        ones[45] = (byte) 128;
        Files.write(new File(folder(), "less").toPath(), ones);
        byte[] other = whole.clone();
        other[0] = 8;
        Files.write(new File(folder(), "other").toPath(), other);
        Files.write(new File(folder(), "zeros").toPath(), new byte[whole.length]);
        byte[] outside = whole.clone();
        outside[9] = '/';
        Files.write(new File(folder(), "outside").toPath(), outside);

        AdsTest next = new AdsTest();
        next.call(first, "rewards", UNIT.getBytes());
        same(id, next.reward());
        same(null, next.reward());
        same(id, String.join(" ", folder().list()));

        same(true, file.renameTo(part));
        next.call(first, "paid", id.getBytes());
        next.call(first, "rewards", UNIT.getBytes());
        same(null, next.reward());
        same(0, folder().list().length);
    }

    /** A link without a file stands for one that Android cannot open for a moment. */
    private void aRewardThatCannotBeReadNowStays() throws Exception {
        earn(1);
        String id = reward(PLACE);
        Path file = new File(folder(), id).toPath();
        Path away = new File(Context.folder, "away").toPath();
        byte[] whole = Files.readAllBytes(file);
        Files.delete(file);
        Files.createSymbolicLink(file, away);
        AdsTest next = new AdsTest();
        next.call(first, "rewards", UNIT.getBytes());
        same(null, next.reward());

        Files.write(away, whole);
        next = new AdsTest();
        next.call(first, "rewards", UNIT.getBytes());
        same(id, next.reward());
        next.call(first, "paid", id.getBytes());
        next.call(first, "rewards", UNIT.getBytes());
        same(null, next.reward());
    }

    private void aRewardWaitsOnTheDiskUntilItIsPaid() throws Exception {
        earn(1);
        String id = reward(PLACE);
        same(null, reward());

        AdsTest next = new AdsTest();
        next.call(first, "rewards", "ca-app-pub-1/3".getBytes());
        same(null, next.reward());
        next.call(first, "rewards", UNIT.getBytes());
        same(id, next.reward());
        next.call(first, "paid", id.getBytes());
        next.call(first, "rewards", UNIT.getBytes());
        same(null, next.reward());
    }

    private void aRewardWithoutAPlaceIsLostAfterAMonth() throws InterruptedException {
        earn(1);
        String id = reward(PLACE);
        File file = new File(folder(), id);
        long month = TimeUnit.DAYS.toMillis(30);

        file.setLastModified(System.currentTimeMillis() - month - 5000);
        AdsTest next = new AdsTest();
        next.call(first, "rewards", UNIT.getBytes());
        same(id, next.reward());
        Handler.pass(60000);
        same(null, next.reward());
        same(true, file.exists());

        file.setLastModified(System.currentTimeMillis() - month + 60000);
        next = new AdsTest();
        Handler.pass(60000);
        next.call(first, "rewards", UNIT.getBytes());
        same(id, next.reward());

        file.setLastModified(System.currentTimeMillis() - month - 5000);
        next = new AdsTest();
        Handler.pass(60000);
        next.call(first, "rewards", UNIT.getBytes());
        same(null, next.reward());
        same(false, file.exists());
        same(true, Log.LINES.toString().contains(UNIT));
    }

    private static void same(Object wanted, Object found) {
        if (!Objects.equals(wanted, found)) {
            throw new AssertionError("wanted " + wanted + " and found " + found);
        }
    }
}
