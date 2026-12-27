# Prototype: draw from an Android tablet

Throwaway code for Milestone 0 of [the plan](../../PLAN.md). It answers one question: does drawing from a tablet's browser feel good enough?

## Try it

1. `cargo run --release`
2. If a firewall is on, let your home network reach port 7878. With ufw (change the range to match your network):
   `sudo ufw allow from 192.168.1.0/24 to any port 7878 proto tcp`
3. Click the tablet icon and scan the QR code with a tablet on the same network. Use Chrome.

Pen draws. One finger pans, two fingers zoom. Holding the pen's button erases. For a tablet without a pen, turn on "Draw with finger".

To remove the firewall rule: `sudo ufw delete allow from 192.168.1.0/24 to any port 7878 proto tcp`

## What to look for

- Does the line keep up with the pen? Do fast curves look smooth or angular?
- Does pressure feel right?
- Does a resting palm draw or move anything?
- The numbers in the tablet's bottom-left corner: delay, samples per second, pressure range.

## Known limits

- One 128×128 canvas. Nothing is saved: closing the window loses the drawing.
- Plain HTTP, so others on the same network could read the traffic.
- The link works until pairing is switched off. The real app should use a one-time code.
- On the PC, only the mouse is supported. Plug-in pen tablets are a separate prototype.
