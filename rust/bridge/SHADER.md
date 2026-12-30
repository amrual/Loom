# Shader programs

LoomCore gives a document program to loom_shader_program, which rejects nonfinite literals. A document shader also gives its name, and a name that can't be a shader function is refused before the program is read. An error message is a bytes answer. Success keeps a checked Program. Swift owns the handle in LoomBridgeObject and shares it between copies. The syntax tree stays in Rust.

The bridge compares exact words for up to eight recent records of at most 4,096 words each. The index uses weak references. Every live handle keeps the checked code alive. Larger programs reuse their own handle without a second copy of the input.

## Program data

Swift extracts version 1 and the kind from the Loom record. It resolves text numbers with Swift's numeric conversions. Remaining fields occupy at most 2,097,152 native u64 words. The first word is the kind index in LoomShaderKind.allCases, followed by g, gv and f. The value tags are

| Word | Value |
| --- | --- |
| 0 through 0xffffffff | unsigned immediate integer |
| 0x100000000 + n | list of n values, with n at most 1,048,576 |
| 0x200000000 | signed integer bits in the next word |
| 0x200000001 | binary64 bits in the next word |
| 0x200000002 or 0x200000003 | false or true |
| 0x200000004 | null or unsupported value |
| 0x200000005 | function followed by p, l, r and b |

The Metal answer is UTF-8 bytes, capped at 16 MiB. The portable language lexer limits source to 256 KiB.

## Filter chains

loom_shader_chain_plan answers the draws of a chain of passes, and writes the 140-float uniforms of its blur draws one after another into a second array, which needs no more than two for each pass without a shader.
