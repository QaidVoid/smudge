package dev.smudge;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.ComponentName;
import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.os.Handler;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import com.google.android.libraries.ads.mobile.sdk.MobileAds;
import com.google.android.libraries.ads.mobile.sdk.banner.AdView;
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAd;
import com.google.android.libraries.ads.mobile.sdk.common.AdActivity;
import com.google.android.libraries.ads.mobile.sdk.common.FakeAd;
import com.google.android.libraries.ads.mobile.sdk.common.FullScreenContentError;
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;
import com.google.android.libraries.ads.mobile.sdk.nativead.FakeNativeAd;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdLoader;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdLoaderCallback;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdView;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardItem;
import com.google.android.ump.FormError;
import com.google.android.ump.UserMessagingPlatform;
import com.google.android.ump.UserMessagingPlatform.OnConsentFormLoadSuccessListener;
import dev.smudge.ads.Ads;
import java.io.File;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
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
        new AdsTest().theServerHearsWhoWatchedAnAd();
        new AdsTest().onlyARealReturnToTheAppCounts();
        new AdsTest().aTaskThatGoesEndsNoApp();
        new AdsTest().anActivityThatIsGoneIsLetGoOf();
        new AdsTest().aReturnCountsAlsoOnANewActivity();
        new AdsTest().anAdForAReturnWaitsForFourHours();
        new AdsTest().onlyTheFirstRunOnAPhoneIsTheFirst();
        new AdsTest().aSlotIsAsHighAsItsAdFromTheStart();
        new AdsTest().aNewWidthGetsANewAdAndTheOldOneGoesOnce();
        new AdsTest().onlyTheLastWidthOfAWindowThatIsPulledCounts();
        new AdsTest().aBannerThatFailedLeavesItsSlotEmpty();
        new AdsTest().aCollapsibleBannerHasToTouchItsEdge();
        new AdsTest().aBannerThatCameTooLateIsDestroyed();
        new AdsTest().withoutConsentNoBannerLoads();
        new AdsTest().aSlotThatGoesTakesItsAdAlong();
        new AdsTest().aBannerLoadsOnlyWhereItCanShow();
        new AdsTest().aBannerThatComesUnderAnAppOpenAdWaits();
        new AdsTest().anAdOutOfSightWaitsAlsoAfterAnAppOpenAd();
        new AdsTest().aBannerThatDoesNotFitGetsNoAd();
        new AdsTest().aLargerAdThatComesAwayFromItsEdgeGoes();
        new AdsTest().anAdInAListIsAsHighAsItTells();
        new AdsTest().theAdThatIsAwayForTheLongestTimeGoesForTheNext();
        new AdsTest().everyPartOfANativeAdIsKnownToGoogle();
        new AdsTest().aNativeAdTakesNewLooksWithoutANewAd();
        new AdsTest().aNativeAdGoesOnce();
        new AdsTest().aNativeAdThatDoesNotFitDoesNotShow();
        new AdsTest().aNativeAdThatNobodySawForAnHourGoes();
        new AdsTest().nativeAdsAndBannersInListsShareTheirRoom();
        new AdsTest().aLargerAdGoesWithItsSlot();
        new AdsTest().aLargerAdWaitsForItsSlot();
        new AdsTest().noBannerShowsUnderAnAppOpenAd();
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

    /** Makes the slot of the place, with a size and an edge. */
    private FrameLayout slot(String how) {
        return (FrameLayout) ads.onCreateView(first, PLACE + " " + how + " 0");
    }

    private static AdView adIn(FrameLayout slot) {
        same(1, slot.children.size());
        return (AdView) slot.children.get(0);
    }

    /** Has the slot ask for its first ad, which nobody has answered yet. */
    private AdView asks(FrameLayout slot, int number) throws InterruptedException {
        google.allowed = true;
        same("ok 1", call(first, "load", load(4, number, UNIT)).now());
        return adIn(slot);
    }

    private void aSlotIsAsHighAsItsAdFromTheStart() throws InterruptedException {
        FrameLayout slot = slot("0 0");
        same(144, slot.layOut(720));
        Handler.pass(0);
        same("9 " + PLACE, event());
        AdView ad = asks(slot, 1);
        same(TEST + "9214589741 360x72", ad.asked.text);
        same(144, slot.layOut(720));
        ad.loading.onAdLoaded(() -> {});
        same("1 1", event());
        same(144, slot.layOut(720));
        call(first, "drop", number(1));
        same(0, slot.children.size());
        same(144, slot.layOut(720));

        int[] heights = {100, 200, 500, 120, 180};
        String[] sizes = {"320x50", "320x100", "300x250", "468x60", "728x90"};
        for (int size = 1; size <= 5; size++) {
            slot = slot(size + " 0");
            same(heights[size - 1], slot.layOut(1500));
            same(TEST + "9214589741 " + sizes[size - 1], asks(slot, 1).asked.text);
        }
    }

    private void aNewWidthGetsANewAdAndTheOldOneGoesOnce() throws InterruptedException {
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        Handler.pass(0);
        same("9 " + PLACE, event());
        AdView old = asks(slot, 1);
        old.loading.onAdLoaded(() -> {});
        same("1 1", event());
        slot.layOut(1600);
        Handler.pass(500);
        same("9 " + PLACE, event());
        call(first, "drop", number(1));
        AdView wide = asks(slot, 2);
        same(TEST + "9214589741 800x160", wide.asked.text);
        call(first, "drop", number(1));
        same(1, old.destroyed);
        same(0, wide.destroyed);
        ads.onDestroyView(first, "", slot);
        same(1, old.destroyed);
        same(1, wide.destroyed);
    }

    private void onlyTheLastWidthOfAWindowThatIsPulledCounts() throws InterruptedException {
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        Handler.pass(0);
        same("9 " + PLACE, event());
        for (int width = 721; width < 730; width++) {
            slot.layOut(width);
            Handler.pass(100);
            same(null, event());
        }
        slot.layOut(720);
        Handler.pass(1000);
        same(null, event());
        slot.layOut(730);
        Handler.pass(499);
        same(null, event());
        Handler.pass(1);
        same("9 " + PLACE, event());
        slot.layOut(740);
        ads.onDestroyView(first, "", slot);
        Handler.pass(1000);
        same(null, event());
    }

    private void aBannerThatFailedLeavesItsSlotEmpty() throws InterruptedException {
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        AdView ad = asks(slot, 1);
        ad.loading.onAdFailedToLoad(new LoadAdError("no fill"));
        same("2 1 no fill", event());
        same(0, slot.children.size());
        same(1, ad.destroyed);
    }

    private void aCollapsibleBannerHasToTouchItsEdge() throws InterruptedException {
        google.allowed = true;
        FrameLayout slot = slot("0 1");
        slot.layOut(720);
        slot.y = View.top + 1;
        String reason = "failed a collapsible banner has to touch the top of the screen";
        same(reason, call(first, "load", load(4, 1, UNIT)).now());
        same(0, slot.children.size());
        slot.y = View.top;
        same(TEST + "9214589741 360x72 top", asks(slot, 2).asked.text);
        slot.y = 0;
        same(TEST + "9214589741 360x72 top", asks(slot, 3).asked.text);

        slot = slot("0 2");
        slot.layOut(720);
        slot.y = View.bottom - 145;
        reason = "failed a collapsible banner has to touch the bottom of the screen";
        same(reason, call(first, "load", load(4, 4, UNIT)).now());
        slot.y = View.bottom - 144;
        same(TEST + "9214589741 360x72 bottom", asks(slot, 5).asked.text);
    }

    private void aBannerThatCameTooLateIsDestroyed() throws InterruptedException {
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        AdView old = asks(slot, 1);
        AdView next = asks(slot, 2);
        same(1, old.destroyed);
        int[] destroyed = {0};
        BannerAd late = () -> destroyed[0]++;
        old.loading.onAdLoaded(late);
        same(null, event());
        same(1, destroyed[0]);
        old.loading.onAdFailedToLoad(new LoadAdError("too late"));
        same(null, event());
        same(next, adIn(slot));
        same(0, next.destroyed);
    }

    private void withoutConsentNoBannerLoads() {
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        google.allowed = false;
        same("ok 0 1", call(first, "load", load(4, 1, UNIT)).now());
        same(0, slot.children.size());
        google.allowed = true;
        Bundle.real = true;
        String own = "failed a release cannot use a test unit of Google, whose ads earn nothing";
        same(own, call(first, "load", load(4, 1, TEST + "9214589741")).now());
        same("ok 1", call(first, "load", load(4, 1, UNIT)).now());
        same(UNIT + " 360x72", adIn(slot).asked.text);
        Bundle.real = false;
    }

    private void aSlotThatGoesTakesItsAdAlong() throws InterruptedException {
        FrameLayout old = slot("0 0");
        old.layOut(720);
        AdView ad = asks(old, 1);
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        ads.onDestroyView(first, "", old);
        same(1, ad.destroyed);
        same(0, asks(slot, 2).destroyed);
        ads.onDestroyView(first, "", slot);
        same("failed its banner does not show", call(first, "load", load(4, 3, UNIT)).now());
    }

    private void aBannerLoadsOnlyWhereItCanShow() throws InterruptedException {
        google.allowed = true;
        FrameLayout slot = slot("0 0");
        same("ok 1", call(first, "load", load(4, 1, UNIT)).now());
        same(0, slot.children.size());
        same(null, event());
        slot.layOut(720);
        Handler.pass(0);
        same("9 " + PLACE, event());
        asks(slot, 2);

        slot.show(false);
        same("ok 1", call(first, "load", load(4, 3, UNIT)).now());
        same(0, slot.children.size());
        slot.layOut(0);
        slot.show(true);
        same(null, event());
        slot.layOut(720);
        Handler.pass(1000);
        same("9 " + PLACE, event());
        asks(slot, 4);

        slot.showWindow(false);
        same("ok 1", call(first, "load", load(4, 5, UNIT)).now());
        same(0, slot.children.size());
        same(null, event());
        slot.showWindow(true);
        same("9 " + PLACE, event());
        same(null, event());
    }

    private void aBannerThatComesUnderAnAppOpenAdWaits() throws InterruptedException {
        google.allowed = true;
        FakeAd over = loaded(3, 1);
        call(first, "show", number(1));
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        same(null, event());
        same("ok 1", call(first, "load", load(4, 2, UNIT)).now());
        same(0, slot.children.size());
        over.watcher.onAdDismissedFullScreenContent();
        same("5 1", event());
        same("9 " + PLACE, event());
        asks(slot, 3);
    }

    private void anAdOutOfSightWaitsAlsoAfterAnAppOpenAd() throws InterruptedException {
        FrameLayout slot = row(1);
        slot.show(true);
        Handler.pass(0);
        same("9 1", event());
        slot.show(false);
        google.allowed = true;
        FakeAd over = loaded(3, 9);
        call(first, "show", number(9));
        fills(1);
        same(0, slot.children.size());
        over.watcher.onAdDismissedFullScreenContent();
        same("5 9", event());
        same(null, event());
        slot.show(true);
        same("9 1", event());
    }

    private void aBannerThatDoesNotFitGetsNoAd() throws InterruptedException {
        google.allowed = true;
        FrameLayout slot = slot("5 0");
        slot.layOut(720);
        String reason = "failed a banner of 728 pixels does not fit there";
        same(reason, call(first, "load", load(4, 1, UNIT)).now());
        same(0, slot.children.size());
        slot.layOut(1455);
        asks(slot, 2);
    }

    private void aLargerAdThatComesAwayFromItsEdgeGoes() throws InterruptedException {
        FrameLayout slot = slot("0 2");
        slot.layOut(720);
        slot.y = View.bottom - 144;
        AdView larger = asks(slot, 1);
        slot.y -= 100;
        larger.loading.onAdLoaded(() -> {});
        String reason = "a collapsible banner has to touch the bottom of the screen";
        same("2 1 " + reason, event());
        same(1, larger.destroyed);
        slot.y += 100;
        same(TEST + "9214589741 360x72 bottom", asks(slot, 2).asked.text);
    }

    /** Makes the slot of a row, whose place and ad have the same number. */
    private FrameLayout row(int place) {
        FrameLayout slot = (FrameLayout) ads.onCreateView(first, place + " 0 0 250");
        slot.layOut(720);
        return slot;
    }

    private void fills(int place) throws InterruptedException {
        google.allowed = true;
        byte[] message = load(4, place, UNIT);
        message[5] = (byte) place;
        same("ok 1", call(first, "load", message).now());
    }

    private void anAdInAListIsAsHighAsItTells() throws InterruptedException {
        FrameLayout slot = row(1);
        same(1, slot.getHeight());
        Handler.pass(0);
        same("9 1", event());
        fills(1);
        AdView ad = adIn(slot);
        same(TEST + "9214589741 360x-250", ad.asked.text);
        ad.high = 300;
        same(1, slot.layOut(720));
        int before = slot.layoutsAsked;
        ad.loading.onAdLoaded(() -> {});
        same("1 1", event());
        same(before + 1, slot.layoutsAsked);
        same(300, slot.layOut(720));
        ad.high = 400;
        same(400, slot.layOut(720));
        call(first, "drop", number(1));
        same(400, slot.layOut(720));
    }

    private void theAdThatIsAwayForTheLongestTimeGoesForTheNext() throws InterruptedException {
        List<FrameLayout> rows = new ArrayList<>();
        for (int place = 1; place <= 7; place++) {
            rows.add(row(place));
            rows.get(place - 1).show(true);
            Handler.pass(0);
            same("9 " + place, event());
        }
        FrameLayout banner = slot("0 0");
        banner.layOut(720);
        AdView elsewhere = asks(banner, 20);
        for (int place = 1; place <= 5; place++) {
            fills(place);
        }
        fills(6);
        same(0, rows.get(5).children.size());
        AdView[] shown = new AdView[5];
        for (int at = 0; at < 5; at++) {
            shown[at] = adIn(rows.get(at));
        }

        rows.get(2).show(false);
        rows.get(0).show(false);
        rows.get(5).show(false);
        rows.get(5).show(true);
        same("9 6", event());
        fills(6);
        same(1, shown[2].destroyed);
        adIn(rows.get(5));
        fills(7);
        same(1, shown[0].destroyed);
        adIn(rows.get(6));

        rows.get(0).show(true);
        same("9 1", event());
        rows.get(1).show(false);
        rows.get(1).show(true);
        same(null, event());
        same(0, shown[1].destroyed);
        rows.get(1).show(false);
        rows.get(0).isAttached = false;
        fills(1);
        same(0, shown[1].destroyed);
        same(0, rows.get(0).children.size());
        rows.get(0).isAttached = true;
        fills(1);
        same(1, shown[1].destroyed);
        fills(1);
        adIn(rows.get(0));
        same(0, shown[3].destroyed + shown[4].destroyed + elsewhere.destroyed);

        call(first, "drop", number(1));
        fills(3);
        fills(2);
        same(0, shown[3].destroyed);
    }

    private static byte[] looks(int text, float size, String label) {
        byte[] name = label.getBytes(StandardCharsets.UTF_8);
        ByteBuffer looks = ByteBuffer.allocate(40 + name.length).order(ByteOrder.LITTLE_ENDIAN);
        for (int color : new int[] {1, text, 3, 4, 5, 6}) {
            looks.putInt(color);
        }
        for (float length : new float[] {8, 4, 12, size}) {
            looks.putFloat(length);
        }
        return looks.put(name).array();
    }

    /** Makes the slot of a native ad, which is a card or a row. */
    private FrameLayout nativeSlot(int place, boolean isCard) {
        FrameLayout slot =
                (FrameLayout) ads.onCreateView(first, place + (isCard ? " 1" : " 0"));
        slot.layOut(720);
        return slot;
    }

    private String loadsNative(int place, int number, String label) {
        return loadsNative(place, number, label, UNIT);
    }

    private String loadsNative(int place, int number, String label, String name) {
        google.allowed = true;
        byte[] looks = looks(2, 16, label);
        byte[] unit = name.getBytes(StandardCharsets.US_ASCII);
        byte[] message =
                ByteBuffer.allocate(13 + looks.length + unit.length)
                        .order(ByteOrder.LITTLE_ENDIAN)
                        .put((byte) 5)
                        .putInt(number)
                        .putInt(place)
                        .putInt(looks.length)
                        .put(looks)
                        .put(unit)
                        .array();
        return call(first, "load", message).now();
    }

    /** Has an ad come into the slot, and returns the view with it. */
    private NativeAdView comes(FrameLayout slot, int place, int number, FakeNativeAd ad)
            throws InterruptedException {
        same("ok 1", loadsNative(place, number, "Ad"));
        same(1, slot.children.size());
        NativeAdView view = (NativeAdView) slot.children.get(0);
        same(null, view.shown);
        NativeAdLoader.Last.loading.onNativeAdLoaded(ad);
        same("1 " + number, event());
        same(ad, view.shown);
        return view;
    }

    /** All views in a view, with itself. */
    private static List<View> all(View view) {
        List<View> all = new ArrayList<>();
        all.add(view);
        if (view instanceof ViewGroup) {
            for (View child : ((ViewGroup) view).children) {
                all.addAll(all(child));
            }
        }
        return all;
    }

    private static String margins(View part) {
        LinearLayout.LayoutParams params = (LinearLayout.LayoutParams) part.params;
        return params.start + " " + params.end;
    }

    private static TextView label(NativeAdView view) {
        ViewGroup page = (ViewGroup) view.children.get(0);
        return (TextView) ((ViewGroup) page.children.get(0)).children.get(0);
    }

    private void everyPartOfANativeAdIsKnownToGoogle() throws InterruptedException {
        for (boolean isCard : new boolean[] {false, true}) {
            for (int side = View.LAYOUT_DIRECTION_LTR; side <= View.LAYOUT_DIRECTION_RTL; side++) {
                FrameLayout slot = nativeSlot(1, isCard);
                slot.setLayoutDirection(side);
                NativeAdView view = comes(slot, 1, 1, new FakeNativeAd());
                String corner = side == View.LAYOUT_DIRECTION_LTR ? " TOP_RIGHT" : " TOP_LEFT";
                same(TEST + "2247696110" + corner, NativeAdLoader.Last.asked);
                same(side, view.getLayoutDirection());
                same(-1, view.params.width);
                same("Ad", label(view).text);
                same(View.VISIBLE, label(view).visibility);
                same(false, view.parts.containsValue(label(view)));
                View header = ((ViewGroup) view.children.get(0)).children.get(0);
                same(48, header.minimumHeight);
                same(80, header.endPadding);

                String[] parts = {"headline", "button", "icon", "body", "advertiser", "media"};
                for (int at = 0; at < parts.length; at++) {
                    View part = view.parts.get(parts[at]);
                    boolean shows = part != null && part.visibility == View.VISIBLE;
                    same(isCard || at < 3, shows);
                    same(part != null, all(view).contains(part));
                    if (shows && part instanceof TextView) {
                        same(parts[at], ((TextView) part).text);
                    }
                }
                View button = view.parts.get("button");
                same(96, button.minimumHeight);
                int padding = view.children.get(0).startPadding;
                same(true, padding > 0);
                same(padding + " " + padding, button.startPadding + " " + button.endPadding);
                View headline = view.parts.get("headline");
                same(View.TEXT_ALIGNMENT_VIEW_START, headline.textAlignment);
                same("0 8", margins(view.parts.get("icon")));
                same(isCard ? "0 0" : "8 0", margins(button));
                if (isCard) {
                    same(336, view.parts.get("media").params.height);
                }
            }
        }
        FakeNativeAd bare = new FakeNativeAd();
        bare.body = null;
        bare.button = "";
        bare.icon = null;
        bare.shape = 0.5f;
        NativeAdView view = comes(nativeSlot(1, true), 1, 1, bare);
        for (String part : new String[] {"body", "button", "icon"}) {
            same(View.GONE, view.parts.get(part).visibility);
        }
        same(672, view.parts.get("media").params.height);

        FakeNativeAd flat = new FakeNativeAd();
        flat.shape = 6;
        view = comes(nativeSlot(1, true), 1, 1, flat);
        same(240, view.parts.get("media").params.height);

        FakeNativeAd plain = new FakeNativeAd();
        plain.picture = null;
        view = comes(nativeSlot(1, true), 1, 1, plain);
        same(null, view.parts.get("media"));
        plain.hasVideo = true;
        view = comes(nativeSlot(1, true), 1, 1, plain);
        same(336, view.parts.get("media").params.height);
    }

    private String looksNew(int place, int text, float size, String label) {
        byte[] looks = looks(text, size, label);
        ByteBuffer message = ByteBuffer.allocate(4 + looks.length).put(number(place)).put(looks);
        return call(first, "look", message.array()).now();
    }

    private void aNativeAdTakesNewLooksWithoutANewAd() throws InterruptedException {
        FrameLayout slot = nativeSlot(1, true);
        same("ok 1", loadsNative(1, 1, "Anzeige"));
        NativeAdView view = (NativeAdView) slot.children.get(0);
        same("ok", looksNew(1, 6, 16, "Annonce"));
        FakeNativeAd ad = new FakeNativeAd();
        NativeAdLoader.Last.loading.onNativeAdLoaded(ad);
        same("1 1", event());
        TextView headline = (TextView) view.parts.get("headline");
        same("Annonce", label(view).text);
        same(6, headline.color);
        same(36f, headline.size);
        GradientDrawable surface = (GradientDrawable) view.children.get(0).background;
        same("1 6 16.0", surface.fill + " " + surface.border + " " + surface.radius);
        same(4, ((GradientDrawable) view.parts.get("button").background).fill);

        view.high = 500;
        same(500, slot.layOut(720));
        int before = slot.layoutsAsked;
        same("ok", looksNew(1, 9, 32, "Ad"));
        same(9, headline.color);
        same(72f, headline.size);
        same(before + 1, slot.layoutsAsked);
        view.high = 800;
        same(800, slot.layOut(720));
        same(view, slot.children.get(0));
        same(0, ad.destroyed);
        same(null, event());
        same("ok", looksNew(77, 9, 32, "Ad"));
    }

    private void aNativeAdGoesOnce() throws InterruptedException {
        FrameLayout slot = nativeSlot(1, true);
        FakeNativeAd old = new FakeNativeAd();
        NativeAdView view = comes(slot, 1, 1, old);
        FakeNativeAd next = new FakeNativeAd();
        comes(slot, 1, 2, next);
        same("1 1", old.destroyed + " " + view.destroyed);
        call(first, "drop", number(1));
        same(0, next.destroyed);
        call(first, "drop", number(2));
        same(1, next.destroyed);
        same(0, slot.children.size());

        same("ok 1", loadsNative(1, 3, "Ad"));
        NativeAdLoaderCallback late = NativeAdLoader.Last.loading;
        call(first, "drop", number(3));
        FakeNativeAd unwanted = new FakeNativeAd();
        late.onNativeAdLoaded(unwanted);
        same(null, event());
        same(1, unwanted.destroyed);

        FakeNativeAd last = new FakeNativeAd();
        comes(slot, 1, 4, last);
        ads.onDestroyView(first, "1 1", slot);
        same(1, last.destroyed);
        same("1 1", old.destroyed + " " + next.destroyed);
    }

    private void aNativeAdThatDoesNotFitDoesNotShow() throws InterruptedException {
        FrameLayout slot = nativeSlot(1, false);
        same("ok 1", loadsNative(1, 1, "Ad"));
        FakeNativeAd video = new FakeNativeAd();
        video.hasVideo = true;
        NativeAdLoader.Last.loading.onNativeAdLoaded(video);
        String reason =
                "the ad has a video, which a row cannot show. At AdMob, set the media type of this"
                        + " ad unit to Image";
        same("2 1 " + reason, event());
        same(1, video.destroyed);
        same(0, slot.children.size());

        slot = nativeSlot(2, true);
        FakeNativeAd fits = new FakeNativeAd();
        fits.hasVideo = true;
        comes(slot, 2, 2, fits);
        same("ok 1", loadsNative(2, 5, "Ad", TEST + "1044960115"));
        same(TEST + "1044960115 TOP_RIGHT", NativeAdLoader.Last.asked);
        slot.layOut(280);
        same("failed the picture of a card needs 120 pixels", loadsNative(2, 3, "Ad"));
        slot.layOut(288);
        same("ok 1", loadsNative(2, 4, "Ad"));
        NativeAdLoader.Last.loading.onAdFailedToLoad(new LoadAdError("no fill"));
        same("2 4 no fill", event());
        same(0, slot.children.size());
    }

    private void aNativeAdThatNobodySawForAnHourGoes() throws InterruptedException {
        FrameLayout slot = nativeSlot(1, true);
        Handler.pass(0);
        same("9 1", event());
        slot.show(false);
        FakeNativeAd ad = new FakeNativeAd();
        comes(slot, 1, 1, ad);
        Handler.pass(TimeUnit.HOURS.toMillis(1));
        slot.show(true);
        same(1, ad.destroyed);
        same("9 1", event());

        slot.show(false);
        FakeNativeAd seen = new FakeNativeAd();
        comes(slot, 1, 2, seen);
        slot.show(true);
        slot.show(false);
        Handler.pass(TimeUnit.HOURS.toMillis(1));
        slot.show(true);
        same(0, seen.destroyed);
        same(null, event());

        FakeNativeAd met = new FakeNativeAd();
        comes(slot, 1, 3, met);
        slot.show(false);
        Handler.pass(TimeUnit.HOURS.toMillis(1));
        slot.show(true);
        same(0, met.destroyed);
    }

    private void nativeAdsAndBannersInListsShareTheirRoom() throws InterruptedException {
        FrameLayout away = nativeSlot(1, true);
        away.show(true);
        FakeNativeAd ad = new FakeNativeAd();
        comes(away, 1, 1, ad);
        away.show(false);
        for (int place = 2; place <= 5; place++) {
            row(place).show(true);
            fills(place);
        }
        same(0, ad.destroyed);
        FrameLayout next = nativeSlot(6, false);
        same("ok 1", loadsNative(6, 6, "Ad"));
        same(1, next.children.size());
        same(1, ad.destroyed);
    }

    private void aLargerAdGoesWithItsSlot() throws InterruptedException {
        FrameLayout slot = slot("0 2");
        slot.y = View.bottom;
        slot.layOut(720);
        Handler.pass(0);
        same("9 " + PLACE, event());
        AdView larger = asks(slot, 1);
        larger.loading.onAdLoaded(() -> {});
        same("1 1", event());

        slot.showWindow(false);
        slot.showWindow(true);
        same(0, larger.destroyed);
        same(null, event());

        slot.show(false);
        same(1, larger.destroyed);
        same(0, slot.children.size());
        same(null, event());
        slot.show(true);
        same("9 " + PLACE, event());

        AdView plain = asks(slot, 2);
        same(TEST + "9214589741 360x72", plain.asked.text);
        slot.show(false);
        slot.show(true);
        same(0, plain.destroyed);
        same(null, event());
    }

    private void aLargerAdWaitsForItsSlot() throws InterruptedException {
        google.allowed = true;
        FrameLayout slot = slot("0 2");
        slot.layOut(720);
        Handler.pass(0);
        same("9 " + PLACE, event());
        slot.show(false);
        same("ok 1", call(first, "load", load(4, 1, UNIT)).now());
        same(0, slot.children.size());
        same(null, event());
        slot.y = View.bottom;
        slot.show(true);
        same("9 " + PLACE, event());
        AdView larger = asks(slot, 2);
        same(TEST + "9214589741 360x72 bottom", larger.asked.text);
        larger.loading.onAdFailedToLoad(new LoadAdError("no fill"));
        same("2 2 no fill", event());
        larger = asks(slot, 3);
        same(TEST + "9214589741 360x72 bottom", larger.asked.text);

        FakeAd over = loaded(3, 4);
        same("ok 1", call(first, "show", number(4)).now());
        same(1, larger.destroyed);
        same(null, event());
        over.watcher.onAdDismissedFullScreenContent();
        same("5 4", event());
        same("9 " + PLACE, event());
    }

    private void noBannerShowsUnderAnAppOpenAd() throws InterruptedException {
        FrameLayout slot = slot("0 0");
        slot.layOut(720);
        AdView banner = asks(slot, 1);
        FakeAd over = loaded(3, 2);
        same("ok 1", call(first, "show", number(2)).now());
        same(View.INVISIBLE, banner.visibility);
        same(144, slot.layOut(720));
        same("ok 1", call(first, "load", load(4, 3, UNIT)).now());
        same(0, slot.children.size());
        same(null, event());
        over.watcher.onAdShowedFullScreenContent();
        same("4 2", event());
        same(View.INVISIBLE, banner.visibility);
        over.watcher.onAdDismissedFullScreenContent();
        same("5 2", event());
        same("9 " + PLACE, event());

        banner = asks(slot, 4);
        over = loaded(3, 6);
        call(first, "show", number(6));
        same(View.INVISIBLE, banner.visibility);
        over.watcher.onAdDismissedFullScreenContent();
        same("5 6", event());
        same(View.VISIBLE, banner.visibility);
        same(0, banner.destroyed);
        FakeAd between = loaded(0, 5);
        call(first, "show", number(5));
        same(first, between.shownOn);
        same(View.VISIBLE, banner.visibility);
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

    private void theServerHearsWhoWatchedAnAd() throws InterruptedException {
        for (int format = 1; format < 3; format++) {
            FakeAd ad = loaded(format, 1);
            byte[] person = "p\u00e9r".getBytes(StandardCharsets.UTF_8);
            byte[] text = "50 \u20ac".getBytes(StandardCharsets.UTF_8);
            byte[] message =
                    ByteBuffer.allocate(8 + person.length + text.length)
                            .order(ByteOrder.LITTLE_ENDIAN)
                            .putInt(1)
                            .putInt(person.length)
                            .put(person)
                            .put(text)
                            .array();
            same("ok 1", call(first, "show", message).now());
            same("p\u00e9r|50 \u20ac", ad.told);

            ad = loaded(format, 2);
            same("ok 1", call(first, "show", number(2)).now());
            same("null", ad.told);
        }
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
