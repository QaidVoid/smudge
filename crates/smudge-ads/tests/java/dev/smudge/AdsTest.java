package dev.smudge;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import com.google.android.libraries.ads.mobile.sdk.MobileAds;
import com.google.android.ump.FormError;
import com.google.android.ump.UserMessagingPlatform;
import com.google.android.ump.UserMessagingPlatform.OnConsentFormLoadSuccessListener;
import dev.smudge.ads.Ads;
import java.util.Objects;

/** Runs the handler of the crate, and answers for Google's libraries. */
final class AdsTest {
    private static final byte[] PLAIN = new byte[3];

    private final UserMessagingPlatform google = UserMessagingPlatform.GOOGLE;
    private final Ads ads = new Ads();
    private final Activity first = new Activity();

    private AdsTest() {
        google.allowed = false;
        google.updated = null;
        google.loaded = null;
        google.shownOn = null;
        google.dismissed = null;
        MobileAds.starts = 0;
        MobileAds.broken = null;
        Log.LINES.clear();
        ads.onResume(first);
    }

    public static void main(String[] args) throws InterruptedException {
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
        System.out.println("ADS_OK");
    }

    private SmudgeReply call(Activity activity, String method, byte[] message) {
        SmudgeReply reply = new SmudgeReply();
        ads.onCall(activity, method, message, reply);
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

    private static void same(Object wanted, Object found) {
        if (!Objects.equals(wanted, found)) {
            throw new AssertionError("wanted " + wanted + " and found " + found);
        }
    }
}
