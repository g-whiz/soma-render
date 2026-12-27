static const uint SIGN_BIT = 0x80000000;
static const float LARGEST_SAMPLE = 1.0e30;
static const float3 LUMINANCE_WEIGHTS = float3(0.2126, 0.7152, 0.0722);

public struct Film
{
    public RWStructuredBuffer<float4> pass;
    public RWStructuredBuffer<float4> sums;
    public RWStructuredBuffer<float4> compensations;
    public RWStructuredBuffer<float4> sequenceSums;
    public RWStructuredBuffer<float4> sequenceCompensations;
    public RWStructuredBuffer<uint> invalidSamples;
    public uint hasSequences;
    public uint sequence;
}

struct Sum<let COUNT : int>
{
    vector<float, COUNT> value;
    vector<float, COUNT> compensation;

    Sum<COUNT> plus(vector<float, COUNT> number)
    {
        precise vector<float, COUNT> corrected = number - compensation;
        precise vector<float, COUNT> total = value + corrected;
        precise vector<float, COUNT> error = (total - value) - corrected;
        return { total, error };
    }
}

public void accumulate(Film film, uint pixel, float3 sample)
{
    bool isValid = all((asuint(sample) & ~SIGN_BIT) <= asuint(LARGEST_SAMPLE));
    if (!isValid)
    {
        sample = float3(0.0);
        InterlockedAdd(film.invalidSamples[0], 1);
    }
    film.pass[pixel] = float4(sample, isValid ? 1.0 : 0.0);

    float4 sums = film.sums[pixel];
    float4 compensations = film.compensations[pixel];
    float count = sums.w + 1.0;
    float invalidCount = compensations.w + (isValid ? 0.0 : 1.0);
    Sum<3> color = { sums.xyz, compensations.xyz };
    color = color.plus(sample);
    film.sums[pixel] = float4(color.value, count);
    film.compensations[pixel] = float4(color.compensation, invalidCount);
    if (film.hasSequences == 0)
        return;

    float luminance = dot(sample, LUMINANCE_WEIGHTS);
    Sum<4> sequences = { film.sequenceSums[pixel], film.sequenceCompensations[pixel] };
    sequences = sequences.plus(select(uint4(0, 1, 2, 3) == film.sequence, luminance, 0.0));
    film.sequenceSums[pixel] = sequences.value;
    film.sequenceCompensations[pixel] = sequences.compensation;
}
