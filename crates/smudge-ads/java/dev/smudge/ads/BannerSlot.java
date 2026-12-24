package dev.smudge.ads;

import android.app.Activity;
import android.graphics.Rect;
import android.os.Bundle;
import android.view.Gravity;
import android.view.View;
import com.google.android.libraries.ads.mobile.sdk.banner.AdSize;
import com.google.android.libraries.ads.mobile.sdk.banner.AdView;
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAd;
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;

/** The slot of a banner. */
final class BannerSlot extends Slot {
    /** The fixed sizes, by the number that Rust gives them. The first one follows the width. */
    private static final AdSize[] SIZES = {
        null,
        AdSize.BANNER,
        AdSize.LARGE_BANNER,
        AdSize.MEDIUM_RECTANGLE,
        AdSize.FULL_BANNER,
        AdSize.LEADERBOARD,
    };

    /** The edges that an ad collapses to, by the number that Rust gives them. */
    private static final String[] EDGES = {null, "top", "bottom"};

    private final int size;

    /** The most that an ad in a list may be high, or zero for a banner elsewhere. */
    private final int highest;

    /** The edge that the next ad collapses to, or null for an ordinary ad. */
    private String edge;

    /** Whether the ad can open a window above the app, which stays when the slot does not show. */
    private boolean canOpen;

    BannerSlot(Activity activity, FullScreen ads, int place, int size, int edge, int highest) {
        super(activity, ads, place, highest != 0);
        this.size = size;
        this.edge = EDGES[edge];
        this.highest = highest;
    }

    private AdSize size(int width) {
        int wide = (int) (width / getResources().getDisplayMetrics().density);
        if (isInList) {
            return AdSize.getInlineAdaptiveBannerAdSize(wide, highest);
        }
        return size == 0
                ? AdSize.getLargeAnchoredAdaptiveBannerAdSize(getContext(), wide)
                : SIZES[size];
    }

    @Override
    int height(int width) {
        return size(width).getHeightInPixels(getContext());
    }

    @Override
    boolean canOpen() {
        return canOpen;
    }

    @Override
    String trouble() {
        AdSize fixed = SIZES[size];
        if (fixed != null && getWidth() + 1 < fixed.getWidthInPixels(getContext())) {
            return "a banner of " + fixed.getWidth() + " pixels does not fit there";
        }
        if (edge == null) {
            return null;
        }
        Rect screen = new Rect();
        getWindowVisibleDisplayFrame(screen);
        int[] at = new int[2];
        getLocationOnScreen(at);
        boolean touches =
                edge.equals("top") ? at[1] <= screen.top : at[1] + getHeight() >= screen.bottom;
        return touches ? null : "a collapsible banner has to touch the " + edge + " of the screen";
    }

    @Override
    View ask(int next, String unit) {
        BannerAdRequest.Builder request = new BannerAdRequest.Builder(unit, size(getWidth()));
        if (edge != null) {
            Bundle extras = new Bundle();
            extras.putString("collapsible", edge);
            request.setGoogleExtrasBundle(extras);
        }
        AdView view = new AdView(getContext());
        canOpen = edge != null;
        view.loadAd(
                request.build(),
                new AdLoadCallback<BannerAd>() {
                    @Override
                    public void onAdLoaded(BannerAd loaded) {
                        FullScreen.THREAD.post(
                                () -> {
                                    if (!has(view)) {
                                        loaded.destroy();
                                        return;
                                    }
                                    String trouble = trouble();
                                    if (trouble == null) {
                                        edge = null;
                                        came(next);
                                    } else {
                                        refuse(next, trouble);
                                    }
                                });
                    }

                    @Override
                    public void onAdFailedToLoad(LoadAdError error) {
                        FullScreen.THREAD.post(
                                () -> {
                                    if (has(view)) {
                                        refuse(next, error.getMessage());
                                    }
                                });
                    }
                });
        return view;
    }

    @Override
    void destroy(View ad) {
        ((AdView) ad).destroy();
    }
}
