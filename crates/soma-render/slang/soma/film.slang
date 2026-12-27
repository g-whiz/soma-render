public struct Film
{
    public RWStructuredBuffer<float4> sums;
    public RWStructuredBuffer<float4> compensations;
}

public void accumulate(Film film, uint pixel, float3 sample)
{
    float3 previous = film.sums[pixel].xyz;
    precise float3 corrected = sample - film.compensations[pixel].xyz;
    precise float3 sum = previous + corrected;
    precise float3 compensation = (sum - previous) - corrected;
    film.sums[pixel] = float4(sum, 0.0);
    film.compensations[pixel] = float4(compensation, 0.0);
}
