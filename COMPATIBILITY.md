# Compatibility

- The mb_adv is currently untested with the Game Boy Micro, Visteon Dockable Entertainment System, Analogue Pocket, and Game Bub.
  It may work on these devices, but support is not guaranteed.
- Certain GBAs may not provide enough power for the mb_adv to function (further testing is needed). To see if your GBA may not provide enough power, see [below](#how-to-determine-your-gbas-board-revision).
- The mb_adv is not compatible with any DMG/GBC/DS system.

## How to determine your GBA's board revision

This is only applicable to the original GBA (AGB-001). Other systems (i.e. GBA SP) are unaffected.

1. Take out the batteries from your GBA
2. Look at the number in the slot at the top of the battery compartment.
3. If the number begins with 02, then your GBA is affected.

![Picture of GBA with the board revision number highlighted](images/GBA-revision.png)

## Low power remedy
If your board is an 02 GBA, uses an IPS display, or uses a LiPo battery instead of AA batteries, the mb_adv may not work without external power (i.e. power bank, phone, computer, AC adapter, etc.)

If you would like to use the mb_adv on these GBAs without plugging in an external power source, this mod may help: [Chis MOD Power Boost V1.2](https://www.aliexpress.us/item/3256812571054093.html).