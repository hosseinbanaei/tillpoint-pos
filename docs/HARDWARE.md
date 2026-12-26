# Hardware

Nothing here is claimed to work until it is tested against the device. The status line in Settings → Hardware
reports only what can be observed.

## Barcode scanners

USB and Bluetooth scanners in "keyboard wedge" mode type the code and press Enter. The terminal treats fast
keystrokes (under 80 ms apart) ending in Enter, while no field has focus, as a scan; typing a code into the search
box and pressing Enter does the same. Lookup is exact on barcode, then SKU. Configure the scanner for Enter suffix
and no prefix. Product barcodes with 8, 12 or 13 digits must have a valid GS1 check digit.

No scanner? Use **Simulate scan** on the terminal, which feeds a real product barcode through the same lookup.

## Receipt printers and cash drawers

ESC/POS thermal printers are supported through raw writes:

| Setting | Target |
| --- | --- |
| Local device | Linux `/dev/usb/lp0` (add your user to the `lp` group) · Windows `\\localhost\ShareName` (printer shared as a raw/generic text device) |
| Network | `host:port`, default port 9100 |
| Simulated | Stores output in the app; shown under Settings → Hardware |

The cash drawer opens with the ESC/POS pulse command through the printer's drawer port (RJ11/RJ12). It fires on
cash sales if enabled, or from the "Open drawer" button. A printer that is off, out of paper or has a stuck
drawer cannot be detected from the host; the sale is still saved and the receipt can be reprinted from Orders.

Receipts are ASCII text at the configured width (default 42 characters, typical for 80 mm paper; use 32 for 58 mm).

## Not implemented

Serial scanners, customer displays, scales, integrated card terminals. Card payments are taken on a separate
terminal and recorded by amount and reference only.
