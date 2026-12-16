package org.github.stella.port;

import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.os.Environment;
import android.system.Os;
import android.util.Log;
import android.view.WindowManager;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

import org.libsdl.app.SDLActivity;

/**
 * Runs the rewritten Artemis engine (libmain.so, Rust) on the player's copy of
 * Stella of The End. Started by StartActivity once the app may read the files.
 *
 * Game folder, first found: the intent extra "data"; the first line of
 * data-path.txt in the app's external files folder
 * (Android/data/org.github.stella.port/files/); /sdcard/StellaOfTheEnd.
 * It holds the Windows installation as is (Stella_of_The_End.exe, the .pfs
 * archives, the movie folder) and the proof of purchase steam-ticket.bin made
 * on the player's PC, never modified. Saves go to its save/ folder, so that they
 * survive uninstalling the app and are easy to copy. The engine keeps the
 * accepted proof of purchase in the app's private storage (getFilesDir()).
 *
 * Optional engine options: options.txt in the game folder (separated by
 * spaces or lines). The extra "args" adds options, for tests.
 */
public class StellaActivity extends SDLActivity {
    private static final String TAG = "Stella";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Temporary files of the engine (videos copied out of the archives) in the
        // app's cache, before SDL starts the engine's thread.
        try {
            Os.setenv("TMPDIR", getCacheDir().getAbsolutePath(), true);
        } catch (Exception e) {
            Log.w(TAG, "TMPDIR: " + e);
        }
        super.onCreate(savedInstanceState);
        WindowManager.LayoutParams lp = getWindow().getAttributes();
        // Draw under the camera cutout (the black bars are drawn by the engine).
        lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        getWindow().setAttributes(lp);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    @Override
    protected String[] getLibraries() {
        return new String[] {"SDL3", "main"};
    }

    /** Called by SDL on its own thread, just before SDL_main. */
    @Override
    protected String[] getArguments() {
        List<String> args = new ArrayList<>();
        File data = new File(dataFolder(this, getIntent()));
        args.add(data.getAbsolutePath());
        args.add("--sauvegardes");
        args.add(new File(data, "save").getAbsolutePath());
        // Private folder where the engine keeps the proof of purchase once accepted.
        args.add("--donnees");
        args.add(getFilesDir().getAbsolutePath());
        addOptionsFile(args, new File(data, "options.txt"));
        Intent i = getIntent();
        String extra = i != null ? i.getStringExtra("args") : null;
        if (extra != null && !extra.trim().isEmpty()) args.addAll(Arrays.asList(extra.trim().split("\\s+")));
        return args.toArray(new String[0]);
    }

    /**
     * The engine's main returned and SDL finished this activity. SDL does not run
     * main twice in one process, so the process ends and the next launch starts afresh.
     */
    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (mSDLMainFinished) System.exit(0);
    }

    static String dataFolder(Context context, Intent i) {
        String data = i != null ? i.getStringExtra("data") : null;
        if (data != null && !data.isEmpty()) return data;
        File ext = context.getExternalFilesDir(null);
        if (ext != null) {
            File f = new File(ext, "data-path.txt");
            if (f.isFile()) {
                try (BufferedReader r = new BufferedReader(new FileReader(f))) {
                    String line = r.readLine();
                    if (line != null && !line.trim().isEmpty()) return line.trim();
                } catch (Exception ignored) {
                }
            }
        }
        return new File(Environment.getExternalStorageDirectory(), "StellaOfTheEnd").getAbsolutePath();
    }

    private static void addOptionsFile(List<String> args, File f) {
        if (!f.isFile()) return;
        try (BufferedReader r = new BufferedReader(new FileReader(f))) {
            String line;
            while ((line = r.readLine()) != null) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#")) continue;
                args.addAll(Arrays.asList(line.split("\\s+")));
            }
        } catch (Exception e) {
            Log.w(TAG, f + ": " + e);
        }
    }
}
