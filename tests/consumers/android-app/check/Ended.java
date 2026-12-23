package dev.smudge.consumer.check;

import android.os.Bundle;
import android.os.FileObserver;
import android.os.Process;
import android.os.SystemClock;
import android.util.Log;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.List;

/**
 * Ends the process of the app while a file is saved, and looks at the next start. {@code run.sh}
 * runs it once for each {@code part} of a {@code point}, which is one of these:
 *
 * <ul>
 *   <li>{@code chosen}: the journal is there, and nothing has happened to the document of before,
 *       which says neither its size nor its date
 *   <li>{@code asked}: the same, while the document takes its time to say what it is
 *   <li>{@code open}: the document of before is about to be opened
 *   <li>{@code half}: a part is written
 *   <li>{@code last}: every byte is written, and the journal does not say so yet
 *   <li>{@code written}: the journal says so, and nothing is cleaned up
 *   <li>{@code away}: a part is written, and the next start cannot reach the document
 *   <li>{@code newer}: the same, and then the person saves to that document again
 * </ul>
 */
public final class Ended extends Exports {
    private static final int LENGTH = 300000;

    private String point;
    private String part;

    /** Whether the process ended at another point than it should have. */
    private boolean missed;

    @Override
    public void onCreate(Bundle arguments) {
        point = arguments.getString("point");
        part = arguments.getString("part");
        super.onCreate(arguments);
    }

    @Override
    void check() throws Exception {
        choice = Shelf.ADDRESS.buildUpon().appendPath("held").appendPath(name()).build();
        if (part.equals("ends")) {
            ends();
        } else if (part.equals("follows")) {
            follows();
        } else {
            hold("");
            open();
            nothingStays();
            String wanted = letters(point.equals("newer") ? 10 : LENGTH);
            holds(wanted.equals(get(choice)), point + ", and the start after that");
        }
        holds(!missed, "AGAIN");
    }

    /** Returns a name whose document says neither its size nor its date, or an ordinary one. */
    private String name() {
        return point.equals("chosen") ? Shelf.MUTE : "a.csv";
    }

    private Bundle held() {
        return documents().call(Shelf.ADDRESS, "held", "", null);
    }

    private void ends() throws Exception {
        hold("");
        open();
        nothingStays();
        boolean isLeft = point.equals("away") || point.equals("newer");
        List<String> untouched = Arrays.asList("chosen", "asked", "open");
        boolean isOld = untouched.contains(point);
        choice = put("held", name(), isOld ? "old" : "", 1000000);
        boolean isJournal = point.equals("chosen") || point.equals("written");
        hold(isLeft ? "half" : isJournal ? "" : point);
        if (point.equals("chosen")) {
            String later = String.valueOf(System.currentTimeMillis() + 3600000);
            for (int number = 1600000000; number < 1600000100; number++) {
                leave("out-" + number, "older");
                leave("to-" + number, journal("chosen", choice).replace(DATE, later));
            }
        }
        FileObserver journal = isJournal ? observer(point.equals("chosen") ? 1 : 4) : null;
        if (journal != null) {
            journal.startWatching();
        }
        tell.invoke(null, "save " + LENGTH + " a.csv");
        await("the point " + point, () -> held().getBoolean("reached"));
        Process.killProcess(Process.myPid());
    }

    /** Ends the process as soon as the journal has been written so many times. */
    @SuppressWarnings("deprecation")
    private FileObserver observer(int times) {
        return new FileObserver(copies.getPath(), FileObserver.MOVED_TO) {
            private int seen;

            @Override
            public void onEvent(int event, String name) {
                if (name != null && name.startsWith("to-") && ++seen == times) {
                    Process.killProcess(Process.myPid());
                }
            }
        };
    }

    /** Compares what is left with the point, before the app sees it. */
    private void left() throws Exception {
        String state = "nothing";
        for (File file : files(copies)) {
            if (file.getName().startsWith("to-") && !file.getName().startsWith("to-16000000")) {
                byte[] text = Files.readAllBytes(file.toPath());
                state = new String(text, StandardCharsets.UTF_8).split("\n")[0];
            }
        }
        long length = length(choice);
        boolean isThere;
        switch (point) {
            case "chosen":
            case "asked":
                isThere = state.equals("chosen") && "old".equals(get(choice));
                break;
            case "open":
                isThere = state.equals("writing") && "old".equals(get(choice));
                break;
            case "last":
            case "written":
                isThere = state.equals(point.equals("last") ? "writing" : point);
                isThere &= length == LENGTH;
                break;
            default:
                isThere = state.equals("writing") && length > 0 && length < LENGTH;
        }
        Log.i("smudge-check", "ended at " + point + ": " + state + ", " + length + " bytes");
        missed = !isThere;
    }

    private void follows() throws Exception {
        left();
        if (missed) {
            hold("");
            return;
        }
        if (point.equals("away") || point.equals("newer")) {
            hold("away");
            open();
            SystemClock.sleep(3000);
            holds(files(copies).length == 2, "the copy and its journal wait");
            hold("");
            if (point.equals("newer")) {
                answers("Saved", "save 10 b.csv", "a newer save to the same document");
                holds(letters(10).equals(get(choice)), "it is whole");
                nothingStays();
            }
            return;
        }
        hold("");
        open();
        nothingStays();
        holds(letters(LENGTH).equals(get(choice)), point + ": the document is whole");
        int writes = held().getInt("writes");
        boolean isWhole = point.equals("last") || point.equals("written");
        holds(writes == (isWhole ? 0 : 1), "it was opened for writing so often: " + writes);
    }
}
