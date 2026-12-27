static const float FRACTION_OF_24_BITS = 1.0 / 16777216.0;

public enum RandomDimension : uint
{
    Camera = 0,
    Direction = 1,
}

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

public float4 unitNumbers(uint4 bits)
{
    return float4(bits >> 8) * FRACTION_OF_24_BITS;
}

public uint4 randomBits(uint pixel, uint sample, uint dimension, uint seed)
{
    return pcg4d(uint4(pixel, sample, dimension, seed));
}

public float4 randomNumbers(uint pixel, uint sample, RandomDimension dimension, uint seed)
{
    return unitNumbers(randomBits(pixel, sample, uint(dimension), seed));
}
