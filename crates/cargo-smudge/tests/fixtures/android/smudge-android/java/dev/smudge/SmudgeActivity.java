package dev.smudge;

import android.app.Activity;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.util.Log;

public final class SmudgeActivity extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        try {
            String library = getPackageManager()
                    .getActivityInfo(getComponentName(), PackageManager.GET_META_DATA)
                    .metaData.getString("android.app.lib_name");
            System.loadLibrary(library);
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
        Log.i("smudge", "the library answers " + Native.answer());
    }
}
