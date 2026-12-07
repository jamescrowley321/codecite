-- Each chunk names the vector it has: the SHA-256 of its embedding input, as `embedding.chunk_sha256` keys it, so search joins the two without hashing chunk text. An index run that embeds fills it; NULL is a chunk with no dense rank. Nothing reads it unless embeddings are on, so an older file reads the same.
ALTER TABLE chunk ADD COLUMN embed_sha256 BLOB;
