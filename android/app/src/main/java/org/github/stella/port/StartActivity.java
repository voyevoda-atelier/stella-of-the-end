package org.github.stella.port;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.provider.Settings;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.io.File;
import java.util.ArrayList;
import java.util.List;

/**
 * Launcher entry: makes sure the app may read the game's files and that they
 * are there before the engine starts, then hands over to StellaActivity
 * (with the same extras).
 *
 * The game's files stay where the player copied them (/sdcard/StellaOfTheEnd), so
 * the app needs "all files access". SDLActivity starts SDL_main as soon as its
 * surface is ready, with no hook to hold it back: asking here, in a plain
 * activity, keeps the engine from looking for the files before access is granted.
 *
 * First launch: the settings page opens by itself; back from it, the game
 * starts if access was granted, otherwise a message with a button to open
 * the settings again is shown. If files or the proof of purchase are missing,
 * the message says which, with a "Try again" button (the app is not closed).
 * The engine itself checks the proof of purchase, and says why if it refuses it.
 */
public class StartActivity extends Activity {
    private static final String ASKED = "asked";
    /** Proof of purchase made on the player's PC (see docs/getting-started.md). */
    static final String TICKET = "steam-ticket.bin";
    /**
     * What the engine cannot start without: the files of the Steam edition for Windows,
     * unmodified (case is not significant), and the proof of purchase.
     */
    private static final String[] REQUIRED = {
        "Stella_of_The_End.exe", "Stella_of_The_End.pfs", "Stella_of_The_End.pfs.000",
        "steam_api64.dll", "artemissteam_achievements64.dll"};

    private boolean asked;   // the settings page (or the permission dialog) was opened
    private boolean away;    // paused since then: back from it in onResume
    private TextView message;
    private Button action;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        asked = savedInstanceState != null && savedInstanceState.getBoolean(ASKED);
        if (hasAccess() && missingFiles().isEmpty()) {
            startGame();
            return;
        }
        setContentView(buildView());
        if (!hasAccess()) {
            if (!asked) askForAccess();
            else showRefused();
        } else {
            showMissing();
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (isFinishing()) return;
        if (hasAccess()) {
            if (missingFiles().isEmpty()) startGame();
            else showMissing();
        } else if (asked && away) {
            showRefused();
        }
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (asked) away = true;
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putBoolean(ASKED, asked);
    }

    private boolean hasAccess() {
        return Environment.isExternalStorageManager();
    }

    private String folder() {
        return StellaActivity.dataFolder(this, getIntent());
    }

    private List<String> missingFiles() {
        List<String> missing = new ArrayList<>();
        String[] names = new File(folder()).list();
        for (String want : REQUIRED) {
            boolean found = false;
            if (names != null) {
                for (String n : names) {
                    if (n.equalsIgnoreCase(want)) {
                        found = true;
                        break;
                    }
                }
            }
            if (!found) missing.add(want);
        }
        // The proof of purchase: in the game folder, or the copy the engine kept.
        boolean ticket = new File(getFilesDir(), TICKET).isFile();
        if (!ticket && names != null) {
            for (String n : names) {
                if (n.equalsIgnoreCase(TICKET)) {
                    ticket = true;
                    break;
                }
            }
        }
        if (!ticket) missing.add(TICKET);
        return missing;
    }

    private void askForAccess() {
        asked = true;
        try {
            startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + getPackageName())));
        } catch (Exception e) {
            startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
        }
    }

    private void startGame() {
        Intent game = new Intent(this, StellaActivity.class);
        Intent from = getIntent();
        if (from != null && from.getExtras() != null) game.putExtras(from.getExtras());
        startActivity(game);
        finish();
        overridePendingTransition(0, 0);
    }

    private void showRefused() {
        if (message == null) return;
        message.setText("Stella of The End reads the game's files where you copied them ("
                + folder() + ").\n\n"
                + "For that, it needs access to all files, which has not been granted. "
                + "Tap \"Open settings\" and allow this app to access all files; "
                + "the game starts when you come back.");
        action.setText("Open settings");
        action.setOnClickListener(v -> askForAccess());
    }

    private void showMissing() {
        if (message == null) return;
        List<String> missing = missingFiles();
        if (missing.size() == 1 && missing.get(0).equals(TICKET)) {
            message.setText("No proof of purchase was found in " + folder() + ".\n\n"
                    + "This engine needs a proof of purchase signed by Steam. On your Windows PC, "
                    + "with Steam open and signed in to the account that owns the game, run "
                    + "outils/steam-ticket.ps1; it writes " + TICKET + ". Copy that file into "
                    + folder() + " within 21 days, then tap \"Try again\". "
                    + "The file is personal: do not share it.\n\n"
                    + "See docs/getting-started.md, \"Proof of purchase\".");
        } else {
            message.setText("The game's files were not found in " + folder() + ".\n\n"
                    + "Copy there the whole folder of your installed game (Steam, Windows): "
                    + "the .exe, the .pfs archives, the two DLLs and the movie folder, and the "
                    + "proof of purchase " + TICKET + " made on your PC. "
                    + "Nothing in it is modified; saves are written in its save folder.\n\n"
                    + "Missing: " + String.join(", ", missing));
        }
        action.setText("Try again");
        action.setOnClickListener(v -> {
            if (missingFiles().isEmpty()) startGame();
            else showMissing();
        });
    }

    private ViewGroup buildView() {
        float dp = getResources().getDisplayMetrics().density;
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER);
        int pad = (int) (32 * dp);
        box.setPadding(pad, pad, pad, pad);

        TextView title = new TextView(this);
        title.setText("Stella of The End");
        title.setTextColor(Color.WHITE);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 22);
        title.setGravity(Gravity.CENTER);
        box.addView(title);

        message = new TextView(this);
        message.setText("Waiting for access to the game's files…");
        message.setTextColor(Color.rgb(0xdd, 0xdd, 0xdd));
        message.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        message.setGravity(Gravity.CENTER);
        message.setMaxWidth((int) (560 * dp));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = (int) (16 * dp);
        lp.bottomMargin = (int) (24 * dp);
        box.addView(message, lp);

        LinearLayout buttons = new LinearLayout(this);
        buttons.setOrientation(LinearLayout.HORIZONTAL);
        buttons.setGravity(Gravity.CENTER);
        action = new Button(this);
        action.setText("Open settings");
        action.setOnClickListener(v -> askForAccess());
        buttons.addView(action);
        Button quit = new Button(this);
        quit.setText("Quit");
        quit.setOnClickListener(v -> finishAndRemoveTask());
        LinearLayout.LayoutParams qp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        qp.leftMargin = (int) (16 * dp);
        buttons.addView(quit, qp);
        box.addView(buttons);

        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(Color.BLACK);
        scroll.addView(box, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        return scroll;
    }
}
