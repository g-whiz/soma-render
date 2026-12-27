static const float FRACTION_OF_24_BITS = 1.0 / 16777216.0;

public enum RandomSet : uint
{
    Camera = 0,
    Direction = 1,
    Light = 2,
    Roulette = 3,
}

static const uint SETS_OF_A_DEPTH = 3;

public struct SampleId
{
    public uint index;
    public uint seed;
    public uint sequence;
}

static const uint4 SOBOL_DIRECTIONS[32] = {
    uint4(0x00000001, 0x00000001, 0x00000001, 0x00000001),
    uint4(0x00000002, 0x00000003, 0x00000003, 0x00000003),
    uint4(0x00000004, 0x00000005, 0x00000006, 0x00000004),
    uint4(0x00000008, 0x0000000f, 0x00000009, 0x0000000a),
    uint4(0x00000010, 0x00000011, 0x00000017, 0x0000001f),
    uint4(0x00000020, 0x00000033, 0x0000003a, 0x0000002e),
    uint4(0x00000040, 0x00000055, 0x00000071, 0x00000045),
    uint4(0x00000080, 0x000000ff, 0x000000a3, 0x000000c9),
    uint4(0x00000100, 0x00000101, 0x00000116, 0x0000011b),
    uint4(0x00000200, 0x00000303, 0x00000339, 0x000002a4),
    uint4(0x00000400, 0x00000505, 0x00000677, 0x0000079a),
    uint4(0x00000800, 0x00000f0f, 0x000009aa, 0x00000b67),
    uint4(0x00001000, 0x00001111, 0x00001601, 0x0000101e),
    uint4(0x00002000, 0x00003333, 0x00003903, 0x0000302d),
    uint4(0x00004000, 0x00005555, 0x00007706, 0x00004041),
    uint4(0x00008000, 0x0000ffff, 0x0000aa09, 0x0000a0c3),
    uint4(0x00010000, 0x00010001, 0x00010117, 0x0001f104),
    uint4(0x00020000, 0x00030003, 0x0003033a, 0x0002e28a),
    uint4(0x00040000, 0x00050005, 0x00060671, 0x000457df),
    uint4(0x00080000, 0x000f000f, 0x000909a3, 0x000c9bae),
    uint4(0x00100000, 0x00110011, 0x00171616, 0x0011a105),
    uint4(0x00200000, 0x00330033, 0x003a3939, 0x002a7289),
    uint4(0x00400000, 0x00550055, 0x00717777, 0x0079e7db),
    uint4(0x00800000, 0x00ff00ff, 0x00a3aaaa, 0x00b6dba4),
    uint4(0x01000000, 0x01010101, 0x01170001, 0x0100011a),
    uint4(0x02000000, 0x03030303, 0x033a0003, 0x030002a7),
    uint4(0x04000000, 0x05050505, 0x06710006, 0x0400079e),
    uint4(0x08000000, 0x0f0f0f0f, 0x09a30009, 0x0a000b6d),
    uint4(0x10000000, 0x11111111, 0x16160017, 0x1f001001),
    uint4(0x20000000, 0x33333333, 0x3939003a, 0x2e003003),
    uint4(0x40000000, 0x55555555, 0x77770071, 0x45004004),
    uint4(0x80000000, 0xffffffff, 0xaaaa00a3, 0xc900a00a),
};

uint4 pcg4d(uint4 value)
{
    value = value * 1664525 + 1013904223;
    value.x += value.y * value.w;
    value.y += value.z * value.x;
    value.z += value.x * value.y;
    value.w += value.y * value.z;
    value ^= value >> 16;
    value.x += value.y * value.w;
    value.y += value.z * value.x;
    value.z += value.x * value.y;
    value.w += value.y * value.z;
    return value;
}

uint4 mixedSeeds(uint4 value)
{
    uint4 seeds = pcg4d(value);
    return seeds ^ (seeds >> 16);
}

uint4 scrambleReversed(uint4 reversed, uint4 seeds)
{
    reversed ^= reversed * 0x3d20adea;
    reversed += seeds;
    reversed *= (seeds >> 16) | 1;
    reversed ^= reversed * 0x05526c56;
    reversed ^= reversed * 0x53a22864;
    return reversed;
}

uint4 reversedSobolPoint(uint reversedIndex)
{
    uint4 point = uint4(0);
    [ForceUnroll]
    for (uint place = 0; place < 32; place++)
        point ^= SOBOL_DIRECTIONS[place] & uint4(0 - ((reversedIndex >> (31 - place)) & 1));
    return point;
}

public float4 unitNumbers(uint4 bits)
{
    return float4(bits >> 8) * FRACTION_OF_24_BITS;
}

public uint4 randomBits(uint pixel, SampleId sample, RandomSet set, uint depth)
{
    uint number = SETS_OF_A_DEPTH * depth + uint(set);
    uint4 seeds = mixedSeeds(uint4(pixel, number, sample.seed, 2 * sample.sequence));
    uint orderSeed = mixedSeeds(uint4(pixel, number, sample.seed, 2 * sample.sequence + 1)).x;
    uint index = scrambleReversed(uint4(reversebits(sample.index)), uint4(orderSeed)).x;
    return reversebits(scrambleReversed(reversedSobolPoint(index), seeds));
}

public float4 randomNumbers(uint pixel, SampleId sample, RandomSet set, uint depth)
{
    return unitNumbers(randomBits(pixel, sample, set, depth));
}

public uint chooseIndex(uint count, inout uint random)
{
    uint carry = ((random & 0xffff) * count) >> 16;
    uint index = ((random >> 16) * count + carry) >> 16;
    random *= count;
    return index;
}
