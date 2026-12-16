package app.pley.android.ui.phone.kit

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SegmentSharesTest {
    @Test
    fun wordsThatFitGetSegmentsAlike() {
        val shares = segmentShares(listOf(40f, 60f, 50f, 84f), beside = 16f, room = 400f)
        assertEquals(List(4) { 100f }, shares.widths)
        assertEquals(1f, shares.scale)
    }

    @Test
    fun aLongWordGetsItsRoomFromTheShortOnes() {
        val words = listOf(45f, 105f, 62f, 108f)
        val shares = segmentShares(words, beside = 16f, room = 400f)
        assertEquals(1f, shares.scale)
        assertEquals(400f, shares.widths.sum(), 0.01f)
        words.zip(shares.widths).forEach { (word, width) -> assertTrue(width >= word + 16f) }
    }

    @Test
    fun wordsTooLongTogetherAreAllWrittenSmallerDownToALimit() {
        val words = listOf(90f, 70f, 160f, 65f)
        val shares = segmentShares(words, beside = 16f, room = 400f)
        assertTrue(shares.scale in 0.75f..0.99f)
        assertTrue(shares.widths.sum() <= 400f)
        words.zip(shares.widths).forEach { (word, width) -> assertTrue(width >= word * shares.scale + 16f) }
        assertEquals(0.75f, segmentShares(words, beside = 16f, room = 200f).scale)
    }
}
