<img align-center style="margin:0 auto;" src="apps/ui/brand.png" alt="oouu" width="110" height="110">

oouu runs on your computer and opens in your usual browser. Check your spending, plan the family week, or prepare reports and drafts from your own files. Try a bundled example to get started.

![oouu totals the sample sales file at MXN 3.50, opens the email draft, connects workflow steps, and sets up a repeat.](docs/media/sales-import-demo.gif)

## Start the Docker preview

The Linux x86-64 bundle keeps your tasks, schedules, and results between starts. Install and start Docker Engine with Docker Compose. Extract the bundle, open a terminal in its folder, and run the launcher. [Docker Engine installation](https://docs.docker.com/engine/install/)

```sh
./start-oouu
```

The launcher loads the included images on the first start and opens your browser on a Linux desktop. You can also open the address printed by oouu. Enter the pairing code and select **Pair browser**, then choose **Try a spending example** on **Today**. Leave oouu running for scheduled tasks. Press **Ctrl+C** to stop and use the same bundle to start again.

If you have the source folder, use **make package-preview** to build a bundle. Building needs internet access to fetch the pinned images and dependencies.

## Local browser preview

These steps are for the current Linux x86-64 preview. To start from the source folder, you'll need a browser, Python 3.12 or later, Node.js 22.22.2, Rust through rustup, Make, and a C compiler. The first start needs internet access to download dependencies. [Node.js download](https://nodejs.org/en/download/archive/v22.22.2) · [Rust installation](https://rust-lang.org/tools/install/)

1. Download and extract the source ZIP. Open a terminal in the extracted folder that contains this README. [Download oouu](https://github.com/n0um3n4/oouu/archive/refs/heads/main.zip)
2. Run these commands.

   ```sh
   npm --prefix apps/ui ci --ignore-scripts
   make browser-demos
   ```

3. Open the address printed in the terminal. Enter the pairing code and select **Pair browser**.

The first command installs packages for this copy of oouu. Use `make browser-demos` to start it again. To stop oouu, press **Ctrl+C** in the terminal.

## Everyday workflow demos

Under **Tasks** in **Try an example**, choose a **Bundled example** and select **Run example**. Oouu opens **Activity**. When the run finishes, select **View preview** next to it to read the result. Use **Refresh runs** if it still shows as running.

**Today** shows dates from your latest results, repeats coming up, tasks waiting for a file, and runs to review. Open a date or run to see its source, or select **Mark done** after checking it.

| Example | What you'll see |
| --- | --- |
| Compare repair quotes | Differences in price and scope, plus questions to ask the repairer |
| Review monthly spending | Monthly totals, refunds, and overlapping statement entries |
| Plan the family week | One schedule with conflicts flagged |
| Track returns and warranties | Deadlines and receipts to check |
| Prepare a job application | A draft based on sample experience, with gaps marked for review |
| Plan meals from the pantry | A week of meals and a shopping list |
| Organize a volunteer event | Missing shifts, double bookings, and a reminder draft |

## Save and reuse a task

Open **Tasks**, choose **Templates**, then select **Use template**. Your copy appears under **My tasks**. Choose **Run now** and attach the file the task asks for. In **Activity**, open the run to see what oouu did and download its results.

Use **Edit** to rename a task or give it tags such as *Weekly* and *Sales*. You can **Make a copy** to try a variation or **Save as template** to reuse its steps. Open **Workflows** to see your files, steps, and results. Select an output and a compatible input to connect them. Select **Save as a task** to name and tag the workflow. Use **Edit script** to import or export an `.oouu` file. [Sample sales workflow](examples/oouu/sales-to-email.oouu)

### Check my spending

In **Tasks → Templates**, choose **Check my spending**. Under **Spending columns** in the workflow, choose a CSV and match its date, description, and amount columns. Choose the currency, date format, and whether charges are positive or negative.

Save the task, then choose **Run now** and attach the statement in **Activity**. Review money in, money out, and the lines used for the calculation. Your column choices are saved with the task. Use one currency per file, dates in the selected format, and up to two decimal digits for amounts. [Sample statement](examples/spending.fixture.csv)

After the next run, open **What changed** to compare it with the previous result. Choose **Open previous run** to check its source rows.

### Plan the family week

Use **Plan the family week** under **Templates**. Attach a small `.ics` calendar export and paste your reminders under **Paste notes**. Put each reminder on a line like `2026-12-11 | Return the school form`. The checklist shows dated reminders, timed scheduling conflicts, and their source lines. Use individual calendar events with explicit time zones for timed events. [Sample calendar](examples/family-calendar.fixture.ics) · [Sample notes](examples/family-notes.fixture.txt)

### Other tasks you can run with your own files

Choose a template in **Tasks**, then select **Run now**. Attach files using the same headings as the samples. Review the result in **Activity**.

| Template | Sample files and result |
| --- | --- |
| Check bills and renewals | [Bills](examples/bills.fixture.csv) gives you amounts and renewal dates. **What changed** shows differences after your next check. |
| Plan home maintenance | [Service log](examples/home-maintenance.fixture.csv) calculates the next date from the service interval you enter. |
| Check returns and warranties | [Receipts](examples/demos/purchase-receipts.csv) and [store policies](examples/return-policy.fixture.csv) give you return and warranty dates and follow-up drafts. |
| Plan meals from the pantry | [Pantry list](examples/pantry.fixture.csv) gives you a meal plan from the bundled choices and a shopping list for missing ingredients. |
| Freelancer Friday | [Timesheet](examples/timesheet.fixture.csv), [invoices](examples/invoices.fixture.csv), and [payments](examples/payments.fixture.csv) give you matched balances, missing entries, and follow-up drafts. |

## Repeat a task

In **My tasks**, select **Repeat**. Choose a daily, weekly, or monthly time and preview the next dates before saving. A monthly repeat on the 31st runs on the last day in shorter months.

oouu runs your repeats even when the browser is closed. Keep oouu running and use the same saved history folder between starts. After sleep or shutdown, oouu catches up on the latest missed repeat. Earlier missed times appear in **Activity**.

When you attach a file, select **Reuse this file in future runs** to keep using it. Otherwise, open **Activity** when the repeat is due to attach a fresh file.

### Watch a folder for new files

Start the Docker bundle with `./start-oouu --choose-folder` and select a dedicated folder. You can also provide a path with `./start-oouu --watch-folder PATH`. Use the same folder choice when starting again.

Open **Repeat** on your task. Under **Watched folder**, select **Connect folder** and enter a file name or its first few letters. For example, **sales-** matches **sales-week.csv**. Select **Save file choice**. When the task repeats, oouu uses one new matching file. If there are several, open **Activity** to select one yourself. Use **Disconnect folder** to stop reading new files.

## Download a model for evaluation

To turn on model downloads in the Docker bundle, stop oouu and start it with this command from the bundle folder.

```sh
COMPOSE_FILE=compose.yaml:compose.models.yaml ./start-oouu
```

With a watched folder, use `COMPOSE_FILE=compose.yaml:compose.override.yaml:compose.models.yaml` to turn on both. From the source folder, use `make browser-setup`. Open the address from the terminal and pair your browser.

1. Open **Settings** to see the evaluation models. The source setup also shows a recommendation based on available memory and storage.
2. Select **Download** beside the candidate you want. The screen shows its size, license, and save location. oouu downloads it from Hugging Face and verifies the file before saving it.
3. Use **Pause download** and **Resume download** if needed. After reopening setup, select **Verify saved file** to check a previously downloaded model.

The Docker bundle keeps models in its own storage. The source setup saves them in `~/.local/share/oouu/models` by default. The downloadable models are for CPU evaluation. The built-in workflows handle bundled examples and sales summaries.

## Import a sales file

The Docker bundle includes spreadsheet imports. If you started from source, stop oouu and run this command in the source folder after the one-time `npm` setup.

```sh
make browser-imports
```

Use `make browser-setup-imports` if you also want model recommendations and downloads in the same session.

1. Open the address printed in the terminal and pair your browser.
2. Under **Summarize a sales file**, choose a file and select **Summarize file**.
3. Select **Check import** to see the total and row count. Try the sample first to see two rows and a total of **MXN 3.50**. [Sample sales CSV](examples/sales-previous.fixture.csv)
4. Open **Review report** to download the calculation and its source details. Open **Review email draft** to download the subject and body as a text file. Copy them into your email app and choose a recipient there.

### Files you can import

Use one file up to **1 MiB (1,048,576 bytes)** with up to **1,000 data rows**. Each row needs a unique order ID, currency `MXN`, and a sale amount. Use a decimal point and up to two decimal digits.

- **CSV** with UTF-8 text and commas. Put three headings on the first row. The headings `order_id`, `currency`, and `amount` work in any order. The Spanish sample shows another accepted set. [CSV with Spanish headings](examples/sales-mapped.fixture.csv)
- **XLSX** with one visible sheet named `Sales`. Put `order_id`, `currency`, and `amount` in columns A through C starting in the first row. Enter order IDs and currency as text, use values and General formatting for amounts, and keep rows and columns visible and unmerged.

## Keep your work

The Docker bundle saves your work between starts. Keep the same bundle and its Docker data. In the source preview, download reports and drafts you want to keep before stopping oouu.

To keep history between sessions, stop oouu after the first launch and use this command to start it again.

```sh
python3 -m scripts.launch_preview --demos-only --state-dir "$HOME/oouu-history"
```

Use the same folder each time. For saved sales reports and drafts, run `make browser-imports` once to prepare the app, then add `--imports` to the command above. The saved history includes the latest import.

## If you get stuck

- **The pairing page won't open.** Check that oouu is still running and use the address it printed. Restart oouu to get a fresh pairing code.
- **Import is still running.** Give it a moment, then select **Check import** again. The first import may take a little longer while Docker gets the file reader ready.
- **The file was rejected.** Check the headings, order IDs, and MXN values. For XLSX, use a copy with formula results pasted as values.
- **Import was interrupted.** Start oouu again and select the spreadsheet to retry.
- **oouu reports low memory or storage.** Close unused apps or free disk space. If an import is already waiting to save, select **Check import** after freeing space.
- **Docker or storage setup is unclear.** Stop oouu, run `make browser-setup`, and follow the steps shown under **Linux preview setup** after pairing.

[License](LICENSE)
