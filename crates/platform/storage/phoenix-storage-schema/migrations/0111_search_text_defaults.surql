-- Phoenix schema migration: 0111_search_text_defaults.surql
--
-- `memory_item.search_text` concatenated `summary`, a `TYPE option<string>`
-- field with no default. SurrealDB stringifies NONE as the literal token
-- "NONE", so every summary-less row was indexed as "... NONE " and
-- `search_text @0@ 'none'` matched all of them (and the BM25 document length
-- was inflated). Redefine the field with an explicit empty default and
-- backfill the rows written under the old expression. Append-only: 0001 is
-- not edited.
-- @phoenix-statement

    DEFINE FIELD OVERWRITE search_text ON TABLE memory_item TYPE string
        VALUE string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' '));

-- @phoenix-statement

    UPDATE memory_item
        SET search_text = string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' '))
        WHERE search_text CONTAINS 'NONE';
