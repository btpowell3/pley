package app.pley.android.player.engine

import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.common.util.Util
import java.io.ByteArrayOutputStream

/** An MPEG-TS segment of silent MP3, as the server's stream copies a file's: tables, then a packet of the stream for each frame. */
@OptIn(markerClass = [UnstableApi::class])
object Mp3Segment {
    private const val PACKET = 188
    private const val TABLES_PID = 0x1000
    private const val AUDIO_PID = 0x100

    /** MPEG-1 layer 3 at 128 kbps, 44.1 kHz, joint stereo: 1,152 samples in 417 bytes, the ones after the header 0, silence. */
    private val FRAME = ByteArray(417).also { bytes(0xFF, 0xFB, 0x90, 0x64).copyInto(it) }
    private const val FRAME_TICKS = 1_152 * 90_000L / 44_100

    fun of(seconds: Int): ByteArray {
        val out = ByteArrayOutputStream()
        // One program, whose tables are on TABLES_PID; in it one stream, of type 3: MPEG-1 audio.
        write(out, 0, 0, bytes(0) + section(0x00, bytes(0x00, 0x01, 0xE0 or (TABLES_PID shr 8), TABLES_PID and 0xFF)))
        write(out, TABLES_PID, 0, bytes(0) + section(0x02, bytes(0xE0 or (AUDIO_PID shr 8), AUDIO_PID and 0xFF, 0xF0, 0x00, 0x03, 0xE0 or (AUDIO_PID shr 8), AUDIO_PID and 0xFF, 0xF0, 0x00)))
        var counter = 0
        for (frame in 0 until seconds * 44_100 / 1_152) counter = write(out, AUDIO_PID, counter, timed(frame * FRAME_TICKS) + FRAME)
        return out.toByteArray()
    }

    private fun bytes(vararg values: Int) = ByteArray(values.size) { values[it].toByte() }

    /** A table of [id] holding [body], with its length and checksum. */
    private fun section(id: Int, body: ByteArray): ByteArray {
        val section = bytes(id, 0xB0, body.size + 9, 0x00, 0x01, 0xC1, 0x00, 0x00) + body
        val crc = Util.crc32(section, 0, section.size, -1)
        return section + bytes(crc ushr 24, crc ushr 16, crc ushr 8, crc)
    }

    /** The header of an audio frame shown at [ticks] of the 90 kHz clock. */
    private fun timed(ticks: Long): ByteArray {
        val t = ticks.toInt()
        val length = FRAME.size + 8
        return bytes(
            0, 0, 1, 0xC0, length shr 8, length, 0x80, 0x80, 5,
            0x21 or ((t ushr 30) shl 1), t ushr 22, 0x01 or ((t ushr 15) shl 1), t ushr 7, 0x01 or (t shl 1),
        )
    }

    /** [payload] in packets of [pid] from [counter] on, the last one filled up; the counter after it. */
    private fun write(out: ByteArrayOutputStream, pid: Int, counter: Int, payload: ByteArray): Int {
        var at = 0
        var count = counter
        while (at < payload.size) {
            val left = payload.size - at
            val room = PACKET - 4
            val start = if (at == 0) 0x40 else 0
            if (left >= room) {
                out.write(bytes(0x47, start or (pid shr 8), pid, 0x10 or (count and 0xF)))
                out.write(payload, at, room)
                at += room
            } else {
                // An adaptation field takes up what the payload doesn't.
                val fill = room - left - 1
                out.write(bytes(0x47, start or (pid shr 8), pid, 0x30 or (count and 0xF), fill))
                if (fill > 0) out.write(bytes(0x00) + ByteArray(fill - 1) { 0xFF.toByte() })
                out.write(payload, at, left)
                at += left
            }
            count++
        }
        return count
    }
}
