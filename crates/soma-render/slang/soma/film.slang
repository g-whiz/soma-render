static const uint SIGN_BIT = 0x80000000;
static const float LARGEST_SAMPLE = 1.0e30;
static const float3 LUMINANCE_WEIGHTS = float3(0.2126, 0.7152, 0.0722);

public struct Film
{
    public RWStructuredBuffer<float4> pass;
    public RWStructuredBuffer<float4> sums;
    public RWStructuredBuffer<float4> compensations;
    public RWStructuredBuffer<float4> moments;
    public RWStructuredBuffer<uint> invalidSamples;
    public uint hasMoments;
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

    bool hasMoments = film.hasMoments != 0;
    float luminance = dot(sample, LUMINANCE_WEIGHTS);
    Sum<4> colorAndMean = { film.sums[pixel], film.compensations[pixel] };
    float4 moments = float4(0.0);
    float distance = 0.0;
    if (hasMoments)
    {
        moments = film.moments[pixel];
        distance = luminance - colorAndMean.value.w;
    }
    float count = moments.x + 1.0;
    colorAndMean = colorAndMean.plus(float4(sample, distance / count));
    film.sums[pixel] = colorAndMean.value;
    film.compensations[pixel] = colorAndMean.compensation;
    if (!hasMoments)
        return;

    Sum<1> squares = { moments.z, moments.w };
    squares = squares.plus(distance * (luminance - colorAndMean.value.w));
    film.moments[pixel] = float4(
        count, moments.y + (isValid ? 0.0 : 1.0), squares.value.x, squares.compensation.x);
}
