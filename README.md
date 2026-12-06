<img src="apps/ui/brand.png" alt="oouu" width="110" height="110">

# oouu

See where your money went, plan the week, or turn a spreadsheet into a report you can share. oouu runs on your computer and opens in the browser you already use. Try a sample first, then use your own files.

![oouu adds up sample sales, opens an email draft, and saves a task to repeat.](docs/media/sales-import-demo.gif)

## Start oouu

The preview is for 64-bit Linux PCs (Intel or AMD). Set up Docker and Docker Compose before opening oouu. [Install Docker](https://docs.docker.com/engine/install/) · [Install Docker Compose](https://docs.docker.com/compose/install/linux/)

<details>
<summary>Install a release from GitHub</summary>

For a published release, save the project's trusted signing file as `oouu-release-signers` in a new folder. With curl and OpenSSH installed, open a terminal in that folder and paste this command.

```sh
curl -q -fsSL --proto '=https' --proto-redir '=https' \
  https://raw.githubusercontent.com/n0um3n4/oouu/d5c38fbec61adf340c11971bf2b1673dc10e1991/deploy/install-oouu \
  -o ./install-oouu &&
  bash ./install-oouu --github ./oouu-release-signers "$HOME/oouu"
```

The command verifies the download and puts oouu in your home folder. [GitHub Releases](https://github.com/n0um3n4/oouu/releases)

</details>

Start Docker, open a terminal in the oouu folder, and run this command.

```sh
./start-oouu
```

1. Give the first start a moment. Open the browser page that appears, or go to `http://127.0.0.1:8787`.
2. Enter the code shown in the terminal, then select **Pair browser**.
3. On **Today**, select **Try a spending example**.

Press **Ctrl+C** in the terminal to stop. For the source download, follow [the preview setup steps](#local-browser-preview).

## Everyday workflow demos

Open **Tasks** and look for **Try an example**. Choose a **Bundled example**, then select **Run example**. When it finishes, select **View preview** in **Activity**.

Try **Compare repair quotes** to spot differences, **Plan the family week** to find schedule clashes, or **Plan meals from the pantry** for a meal plan and shopping list.

## Use your own files

1. Open **Tasks**, then **Templates**. Choose **Use template** on the task you want. If a setup form opens, follow the prompts and select **Save task**.
2. Find your copy under **My tasks** and select **Run now**. When asked for a file, choose it and select **Use this file**.
3. Open **Activity** to review and download your results.

Try **Check my spending** with the sample statement. Match the date, description, and amount columns when oouu asks. [Sample spending file](examples/spending.fixture.csv)

Use **Edit** to give a task a name you’ll recognize. Use **Make a copy** when you want to try a variation, or **Save as template** to use the same steps again. You can also connect steps in **Workflows** and save them as a task.

## Repeat a task

Under **My tasks**, select **Repeat**. Pick when you want it to run, check **Preview dates**, then select **Save repeat**. When adding a file, choose **Reuse this file in future runs** if you’ll use the same one again.

You can close the browser and keep oouu running for your repeats. **Today** shows what’s coming up and which tasks need a file. In the Docker preview, your tasks and results are there when you start again.

<details>
<summary>Look for new files in a folder</summary>

Start the Docker preview with `./start-oouu --choose-folder` and pick a folder just for this task. In **Repeat**, select **Connect folder**, then enter the file name or its first few letters and select **Save file choice**. Use the same folder when you start oouu again.

</details>

## Import a sales file

Sales files are ready to use in the Docker preview. For the source download, use the sales-file startup option. [Source setup](#local-browser-preview)

1. In **Tasks**, find **Summarize a sales file**, choose your spreadsheet, and select **Summarize file**.
2. Select **Check import** to see the total. The sample has two sales that add up to **MXN 3.50**. [Sample sales file](examples/sales-previous.fixture.csv)
3. Open **Review report** to save the details, or **Review email draft** to download a draft you can use in your email app.

<details>
<summary>Which sales files can I use?</summary>

Use one small CSV or Excel (.xlsx) file with up to 1,000 sales and 1 MiB of data. Give each sale its own order ID and use `MXN` for the currency. Enter amounts with a decimal point and up to two decimal places.

- For CSV, use a comma-separated file saved as UTF-8 with `order_id`, `currency`, and `amount` on the first row.
- For Excel, name the sheet `Sales` and put those three headings in columns A to C. Keep a single visible sheet with visible, unmerged rows and columns. Use text for order IDs and currency, and paste amounts as values with General formatting.

</details>

## If you get stuck

- **Need a fresh pairing code?** Restart oouu to get a new code.
- **Waiting for a result?** Give the task a moment. Use **Refresh runs** for an example or **Check import** for a sales file.
- **Having trouble with a spreadsheet?** Try the sample file first, then use the same layout in your own file.

## Local browser preview

<details>
<summary>Set up oouu from the source download</summary>

On a 64-bit Intel or AMD Linux PC, install Python 3.12 or later, Node.js 22.22.2, Rust through rustup, Make, and a C compiler. The first setup uses the internet to fetch what oouu needs. [Node.js download](https://nodejs.org/en/download/archive/v22.22.2) · [Rust installation](https://rust-lang.org/tools/install/)

Unzip the download and open a terminal in the folder that contains this README. Run the two lines below, then open the address shown in the terminal and enter the pairing code. [Download the source ZIP](https://github.com/n0um3n4/oouu/archive/refs/heads/main.zip)

```sh
npm --prefix apps/ui ci --ignore-scripts
make browser-demos
```

Use the second line to start again. With Docker running, use `make browser-imports` to start with sales files, or `make package-preview` to build the bundle in `dist/oouu-docker`.

Download any reports you want to keep before stopping the source preview. To save your history between sessions, start it with `python3 -m scripts.launch_preview --demos-only --state-dir "$HOME/oouu-history"` and use the same folder each time.

</details>

<details>
<summary>Try a local model</summary>

To download a model for evaluation, start the packaged copy with `./start-oouu --models` or the source preview with `make browser-setup`. Pair your browser, open **Settings**, and select **Download** beside a model. You can pause and resume from the same screen.

</details>

[License](LICENSE)
