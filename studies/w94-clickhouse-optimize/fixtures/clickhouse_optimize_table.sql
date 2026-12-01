OPTIMIZE TABLE sample_local FINAL;

OPTIMIZE TABLE sample_db.sample_local ON CLUSTER '{cluster}' PARTITION ID '201901' DEDUPLICATE BY col_a, col_b;

OPTIMIZE TABLE sample_local DEDUPLICATE BY *;
