# VeeBooks Tally Connector — Installation Guide

> Connect your Tally ERP data to VeeBooks in minutes.

---

## What You Need

- **Windows 10 or 11** (64-bit)
- **Tally ERP 9 / TallyPrime** installed and running
- A **VeeBooks account** (provided by your administrator)
- Internet connection

---

## Step 1: Download the Installer

Download **VeeBooks Tally Connector Setup** from the link provided by your VeeBooks administrator.

---

## Step 2: Install the Application

### Windows SmartScreen Notice

Since the application is new and not yet widely distributed, Windows may show a security prompt. This is normal for new software and does not indicate a virus or malware.

**If you see "Windows protected your PC":**

1. Click **"More info"** (the small text link below the warning message)
2. Click **"Run anyway"**
3. The installer will proceed normally

**If your browser blocks the download:**

- In **Chrome**: Click the blocked download notification → Select **"Keep"** or **"Keep anyway"**
- In **Edge**: Click **"Keep"** → **"Keep anyway"** → **"Show more"** → **"Keep anyway"**

**If Windows Defender flags the file:**

1. Open **Windows Security** (search "Windows Security" in Start)
2. Go to **Virus & threat protection** → **Protection history**
3. Find the blocked file → Click **"Actions"** → **"Allow on device"**

### Running the Installer

1. Double-click the downloaded setup file
2. Follow the on-screen prompts
3. The application will install and launch automatically
4. It will also register to **start automatically** when Windows boots (minimised to system tray)

---

## Step 3: Connect to Tally

1. **Start Tally** — Open Tally ERP 9 or TallyPrime on your computer. Make sure a company is loaded.

2. **Open VeeBooks Tally Connector** — If it is not already running, launch it from the Start menu or system tray.

3. **Discover Companies** — The connector will automatically detect Tally running on your machine and show available companies.

4. **Click "Connect"** on the company you want to sync.

5. **Authorise in Browser** — Your browser will open to VeeBooks. Log in (if needed) and approve the connection. You will see a confirmation code — verify it matches the one shown in the connector.

6. **Done** — The company will show **"Connected · Active"** in the connector. Your data will begin syncing automatically.

---

## Step 4: Verify Data in VeeBooks

1. Log in to your VeeBooks dashboard
2. Go to **Connected Apps** in the sidebar
3. You should see your Tally company listed as **Connected**
4. Open **AI Analyst** and ask a question about your data, e.g. *"What are my total sales this month?"*

---

## How the Connector Works

- **Automatic sync**: Data syncs every 60 minutes in the background
- **Manual sync**: Click **"Sync Now"** in the connector to sync immediately
- **System tray**: The connector runs in the background. Click the VeeBooks icon in the system tray to open it
- **One-way push**: The connector only reads from Tally and sends data to VeeBooks. It never writes to Tally.
- **Secure**: All data is transmitted over HTTPS. Your Tally credentials are never stored or sent.

---

## Troubleshooting

| Problem | Solution |
|---------|----------|
| Connector shows "Tally Offline" | Make sure Tally is running with a company open |
| "Connection expired" error | Click "Connect" again to re-authorise |
| Data not appearing in VeeBooks | Click "Sync Now" and wait a few minutes |
| Connector not starting on boot | Search "VeeBooks Tally Connector" in Start menu and launch manually |
| SmartScreen blocks after update | Repeat the "More info" → "Run anyway" steps from Step 2 |

---

## Uninstalling

1. Open **Settings** → **Apps** → **Installed apps**
2. Search for "VeeBooks Tally Connector"
3. Click **Uninstall**

Your VeeBooks data is not affected — only the local connector is removed.

---

## Need Help?

Contact your VeeBooks administrator or reach out to support through the **Help & Guide** section in your VeeBooks dashboard.
