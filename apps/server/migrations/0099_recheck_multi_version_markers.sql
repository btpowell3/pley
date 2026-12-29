-- An episode with more than one file (multiple versions) was compared with its
-- own other copy during audio fingerprinting, which matched the entire credits
-- window. Drop fingerprinted markers on multi-version episodes and analyze
-- them again.
UPDATE marker_analysis SET version = 0
WHERE file_id IN (
    SELECT f.id FROM media_files f
    WHERE f.item_id IN (
        SELECT f2.item_id FROM media_files f2
        JOIN items e ON e.id = f2.item_id
        WHERE e.kind = 'episode'
        GROUP BY f2.item_id
        HAVING COUNT(*) > 1
    )
);
DELETE FROM markers
WHERE source = 'fingerprint'
  AND file_id IN (
    SELECT f.id FROM media_files f
    WHERE f.item_id IN (
        SELECT f2.item_id FROM media_files f2
        JOIN items e ON e.id = f2.item_id
        WHERE e.kind = 'episode'
        GROUP BY f2.item_id
        HAVING COUNT(*) > 1
    )
);
