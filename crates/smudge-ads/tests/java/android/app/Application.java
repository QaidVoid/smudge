package android.app;

import android.os.Bundle;
import java.util.ArrayList;
import java.util.List;

public final class Application {
    public final List<ActivityLifecycleCallbacks> followers = new ArrayList<>();

    public void registerActivityLifecycleCallbacks(ActivityLifecycleCallbacks follower) {
        followers.add(follower);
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
