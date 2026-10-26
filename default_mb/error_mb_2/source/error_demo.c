//
// error_demo.c
// based off brin_demo from libtonc_examples
//

#include <string.h>

#include <tonc.h>
#include "error.h"

int main()
{
	// Init interrupts and VBlank irq.
	irq_init(NULL);
	irq_add(II_VBLANK, NULL);

	// Load palette
	memcpy16(pal_bg_mem, errorPal, errorPalLen / sizeof(u16));
	// Load tiles into CBB 0
	memcpy32(&tile_mem[0][0], errorTiles, errorTilesLen / sizeof(u32));
	// Load map into SBB 30
	memcpy32(&se_mem[30][0], errorMap, errorMapLen / sizeof(u32));

	// set up BG0 for a 4bpp 64x32t map, using
	//   using charblock 0 and screenblock 31
	REG_BG0CNT= BG_CBB(0) | BG_SBB(30) | BG_4BPP | BG_REG_64x32;
	REG_DISPCNT= DCNT_MODE0 | DCNT_BG0;

	// Scroll around some
	REG_BG0HOFS= 0;
	REG_BG0VOFS= 0;
	while(1)
		VBlankIntrWait();

	return 0;
}
