package dev.smudge.consumer.check;

import android.content.res.Configuration;
import android.os.LocaleList;
import java.lang.reflect.Method;

/**
 * Sets the languages of the system, as its settings do, to the tags in the first argument, which
 * have commas between them. Without an argument it writes the ones of now. The shell runs it, since
 * an app may not change them.
 */
public final class Speak {
    private Speak() {}

    public static void main(String[] arguments) throws Exception {
        Object system =
                Class.forName("android.app.ActivityManager").getMethod("getService").invoke(null);
        if (arguments.length == 0) {
            Object now = system.getClass().getMethod("getConfiguration").invoke(system);
            System.out.println(((Configuration) now).getLocales().toLanguageTags());
            return;
        }
        Configuration changed = new Configuration();
        changed.setLocales(LocaleList.forLanguageTags(arguments[0]));
        Configuration.class.getField("userSetLocale").setBoolean(changed, true);
        for (Method method : system.getClass().getMethods()) {
            if (method.getName().equals("updatePersistentConfigurationWithAttribution")) {
                method.invoke(system, changed, "com.android.shell", null);
                return;
            }
        }
        system.getClass()
                .getMethod("updatePersistentConfiguration", Configuration.class)
                .invoke(system, changed);
    }
}
