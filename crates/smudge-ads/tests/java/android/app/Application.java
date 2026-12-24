package android.app;

import android.os.Bundle;
import java.util.ArrayList;
import java.util.List;

public final class Application {
    public final List<ActivityLifecycleCallbacks> followers = new ArrayList<>();

    public void registerActivityLifecycleCallbacks(ActivityLifecycleCallbacks follower) {
        followers.add(follower);
    }

    /** Tells all followers that an activity stopped. */
    public void stop(Activity activity) {
        followers.forEach(follower -> follower.onActivityStopped(activity));
    }

    /** Tells all followers that an activity is gone. */
    public void destroy(Activity activity) {
        followers.forEach(follower -> follower.onActivityDestroyed(activity));
    }

    public interface ActivityLifecycleCallbacks {
        void onActivityCreated(Activity activity, Bundle state);

        void onActivityStarted(Activity activity);

        void onActivityResumed(Activity activity);

        void onActivityPaused(Activity activity);

        void onActivityStopped(Activity activity);

        void onActivitySaveInstanceState(Activity activity, Bundle state);

        void onActivityDestroyed(Activity activity);
    }
}
