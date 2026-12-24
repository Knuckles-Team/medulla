# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: compute calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets
from .shared_base_1 import GraphSource, VectorSource
from .shared_op import Order, Plan


class AdamResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    m: list[float]
    params: list[float]
    v: list[float]


class AmlAlertResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor: int
    kind: str
    rule_id: str
    rule_version: Annotated[int, Field(ge=0)]
    severity: str


class AmlScreenResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alert: AmlAlertResult | None = None


class AnomalyMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_anomalies: Annotated[int, Field(ge=0)]
    n_rows: Annotated[int, Field(ge=0)]
    rows: list[AnomalyRow]
    threshold: float
    written_back: Annotated[int, Field(ge=0)]


class AnomalyRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anomaly_score: float
    id: RowRef
    is_anomaly: bool


class AssociationMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_rules: Annotated[int, Field(ge=0)]
    n_transactions: Annotated[int, Field(ge=0)]
    rules: list[AssociationRuleRow]
    written_back: Annotated[int, Field(ge=0)]


class AssociationRuleRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    antecedent: list[str]
    confidence: float
    consequent: list[str]
    lift: float
    support: float


class CapitalRatiosResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cet1_meets_minimum: bool
    cet1_ratio: float
    leverage_meets_minimum: bool
    leverage_ratio: float
    tier1_ratio: float
    total_capital_meets_minimum: bool
    total_capital_ratio: float


class CausalImpactMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confidence: float
    effect_size: float
    method: str
    post_mean: float
    pre_mean: float
    relative_effect: float
    std_error: float
    written_back: Annotated[int, Field(ge=0)]


class CausalRelationRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: str = Field(..., alias="from")
    to: str


class ClassificationMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classes: list[int]
    n_rows: Annotated[int, Field(ge=0)]
    rows: list[ClassifiedRow]
    written_back: Annotated[int, Field(ge=0)]


class ClassifiedRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: RowRef
    label: int
    proba: list[float]


class ClassifyAlgorithm(str, Enum):
    GAUSSIANNB = "gaussiannb"
    MULTINOMIALNB = "multinomialnb"
    KNN = "knn"
    LOGISTIC = "logistic"
    SVC = "svc"


class AlgorithmScopeView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    in_scope: Annotated[int, Field(ge=0)]
    requested: Annotated[int, Field(ge=0)]


class ClusterAlgorithm(str, Enum):
    DBSCAN = "dbscan"
    HIERARCHICAL = "hierarchical"
    GMM = "gmm"
    KMEDOIDS = "kmedoids"


class ClusterHierarchySummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_edge_count: Annotated[int, Field(ge=0)]
    base_node_count: Annotated[int, Field(ge=0)]
    cached: bool
    graph: str
    levels: Annotated[int, Field(ge=0)]
    top_level_clusters: Annotated[int, Field(ge=0)]


class ClusterMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clusters: list[ClusterRow]
    labels: list[int]
    n_clusters: Annotated[int, Field(ge=0)]
    n_rows: Annotated[int, Field(ge=0)]
    responsibilities: list[list[float]] | None = None
    written_back: Annotated[int, Field(ge=0)]


class ClusterRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    centroid: list[float]
    cluster_id: int
    members: list[RowRef]
    score: float


class CommunityAlgorithm(str, Enum):
    LOUVAIN = "louvain"
    LABELPROP = "labelprop"


class CommunityDetectionView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    communities: list[list[str]]
    scope: AlgorithmScopeView | None = None


class CommunityMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    communities: list[CommunityRow]
    deadline_hit: bool
    modularity: float | None = None
    n_nodes: Annotated[int, Field(ge=0)]
    written_back: Annotated[int, Field(ge=0)]


class CommunityQualityFunction(str, Enum):
    MODULARITY = "modularity"
    CPM = "cpm"


class CommunityRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    density: float
    members: list[str]


class ConvergenceGate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agree: Annotated[int, Field(ge=0)]
    direction: int
    fraction: float
    pass_: bool = Field(..., alias="pass")
    total: Annotated[int, Field(ge=0)]


class CrossEntropyResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grad: list[list[float]]
    loss: float


class DatasetStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    correlation_matrix: list[list[float]]
    maxs: list[float]
    means: list[float]
    mins: list[float]
    n_features: Annotated[int, Field(ge=0)]
    n_samples: Annotated[int, Field(ge=0)]
    stds: list[float]


class NodeScoreView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    score: float


class PageRankView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: AlgorithmScopeView | None = None
    scores: list[NodeScoreView]


class ShortestPathView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    path: list[str] | None = None
    scope: AlgorithmScopeView | None = None


class DirectlyFollowsRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    from_: str = Field(..., alias="from")
    to: str


class DistributionShift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    p_value: float
    shifted: bool
    statistic: float


class DocTerms(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    doc_id: str
    terms: list[TermWeight]


class DpoResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grad_chosen: list[float]
    grad_rejected: list[float]
    loss: float


class EdgeFunctionRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    basis: str
    coefficients: list[float]
    feature: str
    hidden_output: Annotated[int, Field(ge=0)]


class EntityMatchRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    block_key: str
    left: str
    right: str
    similarity: float


class EntityResolutionMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    matches: list[EntityMatchRow]
    n_matches: Annotated[int, Field(ge=0)]
    n_records: Annotated[int, Field(ge=0)]
    written_back: Annotated[int, Field(ge=0)]


class EstimatorParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    C: float | None = None
    alpha: float | None = None
    epsilon: float | None = None
    gamma: float | None = None
    kernel: str | None = None
    l1_ratio: float | None = None
    learning_rate: float | None = None
    max_depth: Annotated[int, Field(ge=0)] | None = None
    max_features: Annotated[int, Field(ge=0)] | None = None
    max_iter: Annotated[int, Field(ge=0)] | None = None
    min_samples_leaf: Annotated[int, Field(ge=0)] | None = None
    min_samples_split: Annotated[int, Field(ge=0)] | None = None
    n_estimators: Annotated[int, Field(ge=0)] | None = None
    random_state: Annotated[int, Field(ge=0)] | None = None
    subsample: float | None = None
    tol: float | None = None


class ExecutionScheduleResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    continuous: bool
    holdings: list[float]
    horizon: float
    objective: float
    permanent_impact: float
    risk_aversion: float
    slices: Annotated[int, Field(ge=0)]
    solver_status: str
    symbol: str
    temporary_impact: float
    total_shares: float
    trades: list[float]
    volatility: float


class FactorRecordResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    factor_id: str
    information_coefficient: float
    information_ratio: float
    input_provenance_keys: list[str]
    rank: Annotated[int, Field(ge=0)]


class Fill(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fill_price: float
    fill_quantity: float
    order_id: str
    side: str


class ForecastAlgorithm(str, Enum):
    ARIMA = "arima"
    HOLTWINTERS = "holtwinters"
    STL = "stl"


class ForecastMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    forecast: list[float]
    horizon: Annotated[int, Field(ge=0)]
    lower: list[float]
    n_obs: Annotated[int, Field(ge=0)]
    residual: list[float] | None = None
    seasonal: list[float] | None = None
    trend: list[float] | None = None
    upper: list[float]
    written_back: Annotated[int, Field(ge=0)]


class ForensicReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accruals_ratio: float
    f_score: int
    flags: list[str]
    m_score: float
    verdict: str
    z_score: float


class GraphLearnParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float | None = None
    basis: str | None = None
    degree: Annotated[int, Field(ge=0)] | None = None
    epochs: Annotated[int, Field(ge=0)] | None = None
    hidden: Annotated[int, Field(ge=0)] | None = None
    lr: float | None = None
    neg_ratio: float | None = None
    seed: Annotated[int, Field(ge=0)] | None = None


class GraphlearnPrediction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_id: str
    n_predicted: Annotated[int, Field(ge=0)]
    predicted: list[PredictedLink]


class GrpoResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grad: list[float]
    loss: float


class GspanMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    n_host_edges: Annotated[int, Field(ge=0)]
    n_host_nodes: Annotated[int, Field(ge=0)]
    patterns: list[SubgraphPatternRow]
    written_back: Annotated[int, Field(ge=0)]


class HawkesFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    beta: float
    branching_ratio: float
    converged: bool
    half_life_seconds: float
    log_likelihood: float
    mu: float


class KMeansResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    centroids: list[list[float]]
    inertia: float
    labels: list[Annotated[int, Field(ge=0)]]
    n_iterations: Annotated[int, Field(ge=0)]


class LinkPrediction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model: str
    n_predicted: Annotated[int, Field(ge=0)]
    predicted: list[PredictedLink]
    written_back: Annotated[int, Field(ge=0)]


class LinkPredictorFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    basis: str
    degree: Annotated[int, Field(ge=0)]
    edge_functions: list[EdgeFunctionRow]
    edge_functions_written: Annotated[int, Field(ge=0)]
    model: Any
    n_edges: Annotated[int, Field(ge=0)]
    n_nodes: Annotated[int, Field(ge=0)]
    train_auc: float


class Linkage(str, Enum):
    SINGLE = "single"
    COMPLETE = "complete"
    AVERAGE = "average"


class MarketMakingQuoteResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask: float
    bid: float
    reservation_price: float
    spread: float
    symbol: str


class MergeProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canonical: str
    kind: str
    members: list[str]
    score: float


class MethodGetShortestPath(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetShortestPath"]
    params: MethodGetShortestPathParams


class MethodGetBlastRadius(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetBlastRadius"]
    params: MethodGetBlastRadiusParams


class MethodDegreeCentrality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DegreeCentrality"]
    params: MethodDegreeCentralityParams


class MethodPageRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PageRank"]
    params: MethodPageRankParams


class MethodPersonalizedPageRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PersonalizedPageRank"]
    params: MethodPersonalizedPageRankParams


class MethodCommunityDetection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CommunityDetection"]
    params: MethodCommunityDetectionParams


class MethodCommunityDetectEphemeral(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CommunityDetectEphemeral"]
    params: MethodCommunityDetectEphemeralParams


class MethodComputeSimilarityEdges(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ComputeSimilarityEdges"]
    params: MethodComputeSimilarityEdgesParams


class MethodResolveCandidates(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ResolveCandidates"]
    params: MethodResolveCandidatesParams


class MethodClusterHierarchyRefresh(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClusterHierarchyRefresh"]
    params: MethodClusterHierarchyRefreshParams


class MethodClusterHierarchyClusters(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClusterHierarchyClusters"]
    params: MethodClusterHierarchyClustersParams


class MethodClusterHierarchyExpand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClusterHierarchyExpand"]
    params: MethodClusterHierarchyExpandParams


class MethodVf2SubgraphMatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Vf2SubgraphMatch"]
    params: MethodVf2SubgraphMatchParams


class MethodMatchOntologyTerms(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MatchOntologyTerms"]
    params: MethodMatchOntologyTermsParams


class MethodBatchL2Normalize(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BatchL2Normalize"]
    params: MethodBatchL2NormalizeParams


class MethodFinanceOptimizePortfolio(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOptimizePortfolio"]
    params: MethodFinanceOptimizePortfolioParams


class MethodFinanceRiskParity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceRiskParity"]
    params: MethodFinanceRiskParityParams


class MethodFinanceBlackLitterman(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceBlackLitterman"]
    params: MethodFinanceBlackLittermanParams


class MethodFinanceEfficientFrontier(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceEfficientFrontier"]
    params: MethodFinanceEfficientFrontierParams


class MethodDsLinearRegression(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsLinearRegression"]
    params: MethodDsLinearRegressionParams


class MethodDsKMeans(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsKMeans"]
    params: MethodDsKMeansParams


class MethodDsPca(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsPca"]
    params: MethodDsPcaParams


class MethodDsComputeStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsComputeStats"]
    params: MethodDsComputeStatsParams


class MethodDsTrainTestSplit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsTrainTestSplit"]
    params: MethodDsTrainTestSplitParams


class MethodDsFitEstimator(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsFitEstimator"]
    params: MethodDsFitEstimatorParams


class MethodDsSoftmax(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsSoftmax"]
    params: MethodDsSoftmaxParams


class MethodDsLogSoftmax(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsLogSoftmax"]
    params: MethodDsLogSoftmaxParams


class MethodDsCrossEntropy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsCrossEntropy"]
    params: MethodDsCrossEntropyParams


class MethodDsDpoLoss(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsDpoLoss"]
    params: MethodDsDpoLossParams


class MethodDsGrpoSurrogate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsGrpoSurrogate"]
    params: MethodDsGrpoSurrogateParams


class MethodDsKlDivergence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsKlDivergence"]
    params: MethodDsKlDivergenceParams


class MethodDsAdamStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsAdamStep"]
    params: MethodDsAdamStepParams


class MethodDsSgdStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsSgdStep"]
    params: MethodDsSgdStepParams


class MethodFinanceVar(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceVar"]
    params: MethodFinanceVarParams


class MethodFinanceCvar(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceCvar"]
    params: MethodFinanceCvarParams


class MethodFinanceMaxDrawdown(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMaxDrawdown"]
    params: MethodFinanceMaxDrawdownParams


class MethodFinanceDrawdownSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceDrawdownSeries"]
    params: MethodFinanceDrawdownSeriesParams


class MethodFinanceDownsideDeviation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceDownsideDeviation"]
    params: MethodFinanceDownsideDeviationParams


class MethodFinanceRiskMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceRiskMetrics"]
    params: MethodFinanceRiskMetricsParams


class MethodFinanceMonteCarloVar(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMonteCarloVar"]
    params: MethodFinanceMonteCarloVarParams


class MethodFinanceStressTest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceStressTest"]
    params: MethodFinanceStressTestParams


class MethodFinanceSignalDecay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSignalDecay"]
    params: MethodFinanceSignalDecayParams


class MethodFinanceCombineAlphas(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceCombineAlphas"]
    params: MethodFinanceCombineAlphasParams


class MethodFinanceCrossSectionalRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceCrossSectionalRank"]
    params: MethodFinanceCrossSectionalRankParams


class MethodFinanceMomentum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMomentum"]
    params: MethodFinanceMomentumParams


class MethodFinanceMeanReversion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMeanReversion"]
    params: MethodFinanceMeanReversionParams


class MethodFinanceTwap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceTwap"]
    params: MethodFinanceTwapParams


class MethodFinanceVwap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceVwap"]
    params: MethodFinanceVwapParams


class MethodFinanceMarketImpact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMarketImpact"]
    params: MethodFinanceMarketImpactParams


class MethodFinancePairsTrading(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinancePairsTrading"]
    params: MethodFinancePairsTradingParams


class MethodFinanceMatchOrders(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMatchOrders"]
    params: MethodFinanceMatchOrdersParams


class MethodFinanceAvellanedaStoikov(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceAvellanedaStoikov"]
    params: MethodFinanceAvellanedaStoikovParams


class MethodFinanceGltQuotes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceGltQuotes"]
    params: MethodFinanceGltQuotesParams


class MethodFinanceLogitQuotes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceLogitQuotes"]
    params: MethodFinanceLogitQuotesParams


class MethodFinanceGlostenMilgromSpread(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceGlostenMilgromSpread"]
    params: MethodFinanceGlostenMilgromSpreadParams


class MethodFinanceExpectedPnlRate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceExpectedPnlRate"]
    params: MethodFinanceExpectedPnlRateParams


class MethodFinanceBreakevenAlpha(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceBreakevenAlpha"]
    params: MethodFinanceBreakevenAlphaParams


class MethodFinanceOfiSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOfiSeries"]
    params: MethodFinanceOfiSeriesParams


class MethodFinanceMicropriceSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMicropriceSeries"]
    params: MethodFinanceMicropriceSeriesParams


class MethodFinanceVpinPm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceVpinPm"]
    params: MethodFinanceVpinPmParams


class MethodFinanceHawkesMle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceHawkesMle"]
    params: MethodFinanceHawkesMleParams


class MethodFinanceHardimanBouchaud(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceHardimanBouchaud"]
    params: MethodFinanceHardimanBouchaudParams


class MethodFinanceKyleLambda(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceKyleLambda"]
    params: MethodFinanceKyleLambdaParams


class MethodFinanceSurveillanceRisk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSurveillanceRisk"]
    params: MethodFinanceSurveillanceRiskParams


class MethodFinanceKellyFraction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceKellyFraction"]
    params: MethodFinanceKellyFractionParams


class MethodFinancePositionSize(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinancePositionSize"]
    params: MethodFinancePositionSizeParams


class MethodFinanceDistributionShift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceDistributionShift"]
    params: MethodFinanceDistributionShiftParams


class MethodFinanceAmlScreen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceAmlScreen"]
    params: MethodFinanceAmlScreenParams


class MethodFinanceCapitalRatios(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceCapitalRatios"]
    params: MethodFinanceCapitalRatiosParams


class MethodFinanceExpectedLoss(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceExpectedLoss"]
    params: MethodFinanceExpectedLossParams


class MethodFinanceSettlementChain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSettlementChain"]
    params: MethodFinanceSettlementChainParams


class MethodFinanceRegimeChain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceRegimeChain"]
    params: MethodFinanceRegimeChainParams


class MethodFinanceExecutionSchedule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceExecutionSchedule"]
    params: MethodFinanceExecutionScheduleParams


class MethodFinanceMarketMakingQuote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMarketMakingQuote"]
    params: MethodFinanceMarketMakingQuoteParams


class MethodFinancePairsSignal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinancePairsSignal"]
    params: MethodFinancePairsSignalParams


class MethodFinanceFactorRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceFactorRank"]
    params: MethodFinanceFactorRankParams


class MethodFinanceBayesianKelly(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceBayesianKelly"]
    params: MethodFinanceBayesianKellyParams


class MethodFinancePosteriorCredibleInterval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinancePosteriorCredibleInterval"]
    params: MethodFinancePosteriorCredibleIntervalParams


class MethodFinanceForensicReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceForensicReport"]
    params: MethodFinanceForensicReportParams


class MethodFinanceMarkovTransitionMatrix(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMarkovTransitionMatrix"]
    params: MethodFinanceMarkovTransitionMatrixParams


class MethodFinanceOrderBookImbalance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOrderBookImbalance"]
    params: MethodFinanceOrderBookImbalanceParams


class MethodFinanceQueueImbalance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceQueueImbalance"]
    params: MethodFinanceQueueImbalanceParams


class MethodFinanceRealizedVolTick(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceRealizedVolTick"]
    params: MethodFinanceRealizedVolTickParams


class MethodFinanceSpreadReversion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSpreadReversion"]
    params: MethodFinanceSpreadReversionParams


class MethodFinanceAlphaCombinationEngine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceAlphaCombinationEngine"]
    params: MethodFinanceAlphaCombinationEngineParams


class MethodFinanceConvergenceGate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceConvergenceGate"]
    params: MethodFinanceConvergenceGateParams


class MethodFinanceEmpiricalKelly(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceEmpiricalKelly"]
    params: MethodFinanceEmpiricalKellyParams


class MethodFinanceSabrImpliedVol(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSabrImpliedVol"]
    params: MethodFinanceSabrImpliedVolParams


class MethodFinanceSabrSmile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSabrSmile"]
    params: MethodFinanceSabrSmileParams


class MethodFinanceSabrCalibrate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSabrCalibrate"]
    params: MethodFinanceSabrCalibrateParams


class MethodRunUdf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RunUdf"]
    params: MethodRunUdfParams


class MethodMineAssociate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineAssociate"]
    params: MethodMineAssociateParams


class MethodMineCluster(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineCluster"]
    params: MethodMineClusterParams


class MethodMineAnomaly(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineAnomaly"]
    params: MethodMineAnomalyParams


class MethodMineClassifyFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineClassifyFit"]
    params: MethodMineClassifyFitParams


class MethodMineReduce(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineReduce"]
    params: MethodMineReduceParams


class MethodGraphLearnFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphLearnFit"]
    params: MethodGraphLearnFitParams


class MethodGraphLearnPredict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphLearnPredict"]
    params: MethodGraphLearnPredictParams


class MethodMiningPipelineEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MiningPipelineEvaluate"]
    params: MethodMiningPipelineEvaluateParams


class MethodMiningPipelineServe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MiningPipelineServe"]
    params: MethodMiningPipelineServeParams


class MethodMiningPipelinePredict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MiningPipelinePredict"]
    params: MethodMiningPipelinePredictParams


class MethodMiningPipelineCompare(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MiningPipelineCompare"]
    params: MethodMiningPipelineCompareParams


class MethodMineSequence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineSequence"]
    params: MethodMineSequenceParams


class MethodMineForecast(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineForecast"]
    params: MethodMineForecastParams


class MethodMineText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineText"]
    params: MethodMineTextParams


class MethodMineSubgraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineSubgraph"]
    params: MethodMineSubgraphParams


class MethodMineEntityResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineEntityResolve"]
    params: MethodMineEntityResolveParams


class MethodMineCausalImpact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineCausalImpact"]
    params: MethodMineCausalImpactParams


class MethodMineProcess(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineProcess"]
    params: MethodMineProcessParams


class MethodMineRootCause(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineRootCause"]
    params: MethodMineRootCauseParams


class MethodMineRiskPropagation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineRiskPropagation"]
    params: MethodMineRiskPropagationParams


class MethodMineOntologyGap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineOntologyGap"]
    params: MethodMineOntologyGapParams


class MethodMineRetrievalQuality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineRetrievalQuality"]
    params: MethodMineRetrievalQualityParams


class MethodMineCommunity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineCommunity"]
    params: MethodMineCommunityParams


class MethodFinanceOrderReceiptGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOrderReceiptGet"]
    params: MethodFinanceOrderReceiptGetParams


class MethodFinancePatternClassify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinancePatternClassify"]
    params: MethodFinancePatternClassifyParams


class MethodFinanceProfitAttribution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceProfitAttribution"]
    params: MethodFinanceProfitAttributionParams


class MethodGraphLearnPredictNary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphLearnPredictNary"]
    params: MethodGraphLearnPredictNaryParams


class MethodWalletKeyTrustGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WalletKeyTrustGet"]
    params: MethodWalletKeyTrustGetParams


class MethodFinanceAccountProject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceAccountProject"]
    params: MethodFinanceAccountProjectParams


class MethodFinancePerformance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinancePerformance"]
    params: MethodFinancePerformanceParams


class MethodBatchL2NormalizeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    vectors: list[list[float]]


class MethodClusterHierarchyClustersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    level: Annotated[int, Field(ge=0)]
    parent_cluster_id: str | None = None


class MethodClusterHierarchyExpandParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cluster_id: str


class MethodClusterHierarchyRefreshParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str | None = None
    resolution: float | None = None
    seed: Annotated[int, Field(ge=0)] | None = None


class MethodCommunityDetectEphemeralParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[MethodCommunityDetectEphemeralParamsEdgesItem]
    node_ids: list[str]
    quality: CommunityQualityFunction | None = None
    resolution: float


class MethodCommunityDetectionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str] | None = None
    resolution: float


class MethodComputeSimilarityEdgesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    threshold: float


class MethodDegreeCentralityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodDsAdamStepParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    beta1: float
    beta2: float
    eps: float
    grads: list[float]
    lr: float
    m: list[float]
    params: list[float]
    t: Annotated[int, Field(ge=0)]
    v: list[float]


class MethodDsComputeStatsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data: list[list[float]]


class MethodDsCrossEntropyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    labels: list[Annotated[int, Field(ge=0)]]
    logits: list[list[float]]


class MethodDsDpoLossParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    beta: float
    policy_chosen: list[float]
    policy_rejected: list[float]
    ref_chosen: list[float]
    ref_rejected: list[float]


class MethodDsFitEstimatorParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    estimator: str
    params: EstimatorParams | None = None
    x: list[list[float]]
    y: list[float]


class MethodDsGrpoSurrogateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    advantage: list[float]
    clip_eps: float
    logprob: list[float]
    old_logprob: list[float]


class MethodDsKMeansParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data: list[list[float]]
    k: Annotated[int, Field(ge=0)]
    max_iter: Annotated[int, Field(ge=0)]


class MethodDsKlDivergenceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logprob: list[float]
    ref_logprob: list[float]


class MethodDsLinearRegressionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    x: list[list[float]]
    y: list[float]


class MethodDsLogSoftmaxParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logits: list[float]


class MethodDsPcaParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data: list[list[float]]
    n_components: Annotated[int, Field(ge=0)]


class MethodDsSgdStepParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grads: list[float]
    lr: float
    params: list[float]


class MethodDsSoftmaxParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logits: list[float]
    temperature: float


class MethodDsTrainTestSplitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data: list[list[float]]
    labels: list[float]
    seed: Annotated[int, Field(ge=0)]
    shuffle: bool
    test_ratio: float


class MethodFinanceAlphaCombinationEngineParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lookback: Annotated[int, Field(ge=0)]
    returns_matrix: list[list[float]]


class MethodFinanceAmlScreenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor: int
    rule_id: str
    threshold_minor: int
    version: Annotated[int, Field(ge=0)]


class MethodFinanceAvellanedaStoikovParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gamma: float
    inventory: float
    kappa: float
    mid: float
    sigma: float
    tau: float


class MethodFinanceBayesianKellyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    beta: float
    c: float
    n_quadrature: Annotated[int, Field(ge=0)]


class MethodFinanceBlackLittermanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cov_matrix: list[list[float]]
    market_weights: list[float]
    pick_matrix: list[list[float]]
    risk_aversion: float
    tau: float
    views: list[float]


class MethodFinanceBreakevenAlphaParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delta: float
    p: float
    v_h: float
    v_l: float


class MethodFinanceCapitalRatiosParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at1: int
    cet1: int
    risk_weighted_assets: int
    tier2: int
    total_exposure: int


class MethodFinanceCombineAlphasParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    signals: list[list[float]]
    weights: list[float]


class MethodFinanceConvergenceGateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    min_agree: Annotated[int, Field(ge=0)]
    strengths: list[float]
    strong_threshold: float


class MethodFinanceCrossSectionalRankParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cross_section: list[list[float]]


class MethodFinanceCvarParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confidence: float
    returns: list[float]


class MethodFinanceDistributionShiftParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    current: list[float]
    reference: list[float]
    threshold: float


class MethodFinanceDownsideDeviationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    returns: list[float]
    target: float


class MethodFinanceDrawdownSeriesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    returns: list[float]


class MethodFinanceEfficientFrontierParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cov_matrix: list[list[float]]
    expected_returns: list[float]
    target_return: float


class MethodFinanceEmpiricalKellyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    b: float
    historical_returns: list[float]
    n_simulations: Annotated[int, Field(ge=0)]
    p: float
    seed: Annotated[int, Field(ge=0)]


class MethodFinanceExecutionScheduleParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    continuous: bool
    horizon: float
    permanent_impact: float
    risk_aversion: float
    slices: Annotated[int, Field(ge=0)]
    symbol: str
    temporary_impact: float
    total_shares: float
    volatility: float


class MethodFinanceExpectedLossParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ead_minor: int
    lgd: float
    pd: float


class MethodFinanceExpectedPnlRateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a: float
    alpha: float
    delta: float
    kappa: float
    p: float
    v_h: float
    v_l: float


class MethodFinanceFactorRankParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    factor_ids: list[str]
    forward_returns: list[float]
    provenance_keys: list[list[str]]
    signals: list[list[float]]


class MethodFinanceForensicReportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prior_year: YearData
    this_year: YearData


class MethodFinanceGlostenMilgromSpreadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    p: float


class MethodFinanceGltQuotesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a: float
    gamma: float
    inventory: float
    kappa: float
    mid: float
    sigma: float


class MethodFinanceHardimanBouchaudParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_windows: Annotated[int, Field(ge=0)]
    t_horizon: float
    times: list[float]


class MethodFinanceHawkesMleParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_iter: Annotated[int, Field(ge=0)]
    t_horizon: float
    times: list[float]


class MethodFinanceKellyFractionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    c: float
    fraction: float
    q: float


class MethodFinanceKyleLambdaParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    price_changes: list[float]
    signed_order_flow: list[float]


class MethodFinanceLogitQuotesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    boundary_m: float
    gamma: float
    inventory: float
    kappa: float
    p_mid: float
    sigma: float
    tau: float


class MethodFinanceMarketImpactParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    average_daily_volume: float
    daily_volatility: float
    impact_coefficient: float
    order_quantity: float


class MethodFinanceMarketMakingQuoteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    inventory: float
    mid: float
    order_arrival_decay: float
    risk_aversion: float
    symbol: str
    time_remaining: float
    volatility: float


class MethodFinanceMarkovTransitionMatrixParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_states: Annotated[int, Field(ge=0)]
    states: list[Annotated[int, Field(ge=0)]]


class MethodFinanceMatchOrdersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    orders: list[Order]


class MethodFinanceMaxDrawdownParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    returns: list[float]


class MethodFinanceMeanReversionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    values: list[float]
    window: Annotated[int, Field(ge=0)]


class MethodFinanceMicropriceSeriesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask_px: list[float]
    ask_sz: list[float]
    bid_px: list[float]
    bid_sz: list[float]


class MethodFinanceMomentumParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lookback: Annotated[int, Field(ge=0)]
    prices: list[float]


class MethodFinanceMonteCarloVarParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confidence: float
    mean: float
    n_simulations: Annotated[int, Field(ge=0)]
    std_dev: float


class MethodFinanceOfiSeriesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask_px: list[float]
    ask_sz: list[float]
    bid_px: list[float]
    bid_sz: list[float]
    ts: list[float]
    window_secs: float


class MethodFinanceOptimizePortfolioParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cov_matrix: list[list[float]]
    expected_returns: list[float]
    max_weight: float | None = None
    min_weight: float | None = None
    risk_free_rate: float


class MethodFinanceOrderBookImbalanceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    v_ask: list[float]
    v_bid: list[float]


class MethodFinancePairsSignalParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_z: float
    hedge_ratio: float
    x: list[float]
    x_name: str
    y: list[float]
    y_name: str


class MethodFinancePairsTradingParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lookback: Annotated[int, Field(ge=0)]
    prices_a: list[float]
    prices_b: list[float]


class MethodFinancePositionSizeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accuracy: float
    fraction: float | None = None
    max_risk: float | None = None
    series_revision: str | None = None
    win_loss_ratio: float


class MethodFinancePosteriorCredibleIntervalParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    beta: float
    level: float


class MethodFinanceQueueImbalanceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask_q: list[float]
    ask_rate: list[float]
    bid_q: list[float]
    bid_rate: list[float]


class MethodFinanceRealizedVolTickParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mid: list[float]
    window: Annotated[int, Field(ge=0)]


class MethodFinanceRegimeChainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    horizon: Annotated[int, Field(ge=0)]
    returns: list[float]
    threshold: float


class MethodFinanceRiskMetricsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    returns: list[float]
    risk_free_rate: float


class MethodFinanceRiskParityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cov_matrix: list[list[float]]


class MethodFinanceSabrCalibrateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    beta: float
    f: float
    market_vols: list[float]
    strikes: list[float]
    t: float


class MethodFinanceSabrImpliedVolParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    beta: float
    f: float
    k: float
    nu: float
    rho: float
    t: float


class MethodFinanceSabrSmileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    beta: float
    f: float
    nu: float
    rho: float
    strikes: list[float]
    t: float


class MethodFinanceSettlementChainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor: int
    beneficiary: str
    correspondents: list[str]
    origin: str


class MethodFinanceSignalDecayParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    half_life: float
    signal: list[float]


class MethodFinanceSpreadReversionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask_px: list[float]
    bid_px: list[float]
    window: Annotated[int, Field(ge=0)]


class MethodFinanceStressTestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cov_matrix: list[list[float]]
    expected_returns: list[float]
    shock_factors: list[float]
    weights: list[float]


class MethodFinanceSurveillanceRiskParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline_sigma: float
    buy_vol: list[float]
    p_mean: list[float]
    price_changes: list[float]
    sell_vol: list[float]
    signed_flow: list[float]


class MethodFinanceTwapParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    interval_secs: Annotated[int, Field(ge=0)]
    n_slices: Annotated[int, Field(ge=0)]
    start_time: Annotated[int, Field(ge=0)]
    total_quantity: float


class MethodFinanceVarParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confidence: float
    returns: list[float]


class MethodFinanceVpinPmParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    buy_vol: list[float]
    p_mean: list[float]
    sell_vol: list[float]


class MethodFinanceVwapParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    interval_secs: Annotated[int, Field(ge=0)]
    start_time: Annotated[int, Field(ge=0)]
    total_quantity: float
    volume_profile: list[float]


class MethodGetBlastRadiusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_depth: Annotated[int, Field(ge=0)]
    node_id: str


class MethodGetShortestPathParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str] | None = None
    source_id: str
    target_id: str


class MethodGraphLearnFitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    params: GraphLearnParams | None = None
    source: GraphSource
    writeback: bool | None = None


class MethodGraphLearnPredictParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_pairs: MethodGraphLearnPredictParamsCandidatePairs = Field(
        default_factory=list
    )
    model: Any
    source: GraphSource
    top_k: Annotated[int, Field(ge=0)] | None = None
    writeback: bool | None = None


class MethodMatchOntologyTermsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: str


class MethodMineAnomalyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: AnomalyAlgorithm | None = None
    as_claim: bool | None = None
    features: list[list[float]] = Field(default_factory=list)
    gamma: float | None = None
    k: Annotated[int, Field(ge=0)] | None = None
    kernel: SvmKernel | None = None
    n_trees: Annotated[int, Field(ge=0)] | None = None
    nu: float | None = None
    plan: Plan | None = None
    sample_size: Annotated[int, Field(ge=0)] | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    source: VectorSource | None = None
    threshold: float | None = None
    values: list[float] = Field(default_factory=list)
    writeback: bool | None = None


class MethodMineAssociateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: MineAlgorithm | None = None
    as_claim: bool | None = None
    min_confidence: float | None = None
    min_support: float | None = None
    source: TransactionSource | None = None
    transactions: list[list[str]] | None = None
    writeback: bool | None = None


class MethodMineCausalImpactParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    control: list[float] = Field(default_factory=list)
    intervention_index: Annotated[int, Field(ge=0)] | None = None
    series: list[float] = Field(default_factory=list)
    series_id: str | None = None
    writeback: bool | None = None


class MethodMineClassifyFitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: ClassifyAlgorithm | None = None
    alpha: float | None = None
    c: float | None = None
    epochs: Annotated[int, Field(ge=0)] | None = None
    k: Annotated[int, Field(ge=0)] | None = None
    l2: float | None = None
    lr: float | None = None
    plan: Plan | None = None
    source: VectorSource | None = None
    x: list[list[float]] = Field(default_factory=list)
    y: list[int] = Field(default_factory=list)


class MethodMineClusterParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: ClusterAlgorithm | None = None
    as_claim: bool | None = None
    eps: float | None = None
    features: list[list[float]] = Field(default_factory=list)
    k: Annotated[int, Field(ge=0)] | None = None
    linkage: Linkage | None = None
    max_iter: Annotated[int, Field(ge=0)] | None = None
    min_pts: Annotated[int, Field(ge=0)] | None = None
    plan: Plan | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    source: VectorSource | None = None
    writeback: bool | None = None


class MethodMineCommunityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: CommunityAlgorithm | None = None
    as_claim: bool | None = None
    label: str | None = None
    max_iterations: Annotated[int, Field(ge=0)] | None = None
    resolution: float | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    weighted: bool | None = None
    writeback: bool | None = None


class MethodMineEntityResolveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    block_keys: list[str] = Field(default_factory=list)
    bucket_precision: int | None = None
    ids: list[str] = Field(default_factory=list)
    records: list[list[str]] = Field(default_factory=list)
    source: VectorSource | None = None
    threshold: float | None = None
    vectors: list[list[float]] = Field(default_factory=list)
    writeback: bool | None = None


class MethodMineForecastParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: ForecastAlgorithm | None = None
    alpha: float | None = None
    as_claim: bool | None = None
    beta: float | None = None
    confidence: float | None = None
    d: Annotated[int, Field(ge=0)] | None = None
    gamma: float | None = None
    horizon: Annotated[int, Field(ge=0)] | None = None
    p: Annotated[int, Field(ge=0)] | None = None
    period: Annotated[int, Field(ge=0)] | None = None
    q: Annotated[int, Field(ge=0)] | None = None
    series_id: str | None = None
    values: list[float] = Field(default_factory=list)
    writeback: bool | None = None


class MethodMineOntologyGapParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    label: str | None = None
    writeback: bool | None = None


class MethodMineProcessParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    process_id: str | None = None
    traces: list[list[str]] = Field(default_factory=list)
    writeback: bool | None = None


class MethodMineReduceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: ReduceAlgorithm | None = None
    as_claim: bool | None = None
    epochs: Annotated[int, Field(ge=0)] | None = None
    labels: list[int] = Field(default_factory=list)
    lr: float | None = None
    min_dist: float | None = None
    n_components: Annotated[int, Field(ge=0)] | None = None
    n_neighbors: Annotated[int, Field(ge=0)] | None = None
    perplexity: float | None = None
    plan: Plan | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    source: VectorSource | None = None
    writeback: bool | None = None
    x: list[list[float]] = Field(default_factory=list)


class MethodMineRetrievalQualityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    k: Annotated[int, Field(ge=0)] | None = None
    query_id: str | None = None
    traces: list[RetrievalTraceSpec] = Field(default_factory=list)
    writeback: bool | None = None


class MethodMineRiskPropagationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    damping: float | None = None
    edges: list[MethodMineRiskPropagationParamsEdgesItem] = Field(default_factory=list)
    max_iterations: Annotated[int, Field(ge=0)] | None = None
    model: RiskModel | None = None
    nodes: list[str] = Field(default_factory=list)
    seed: list[float] = Field(default_factory=list)
    tolerance: float | None = None
    writeback: bool | None = None


class MethodMineRootCauseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    decay: float | None = None
    edges: list[MethodMineRootCauseParamsEdgesItem] = Field(default_factory=list)
    max_hops: Annotated[int, Field(ge=0)] | None = None
    nodes: list[str] = Field(default_factory=list)
    scores: list[float] = Field(default_factory=list)
    symptom: str | None = None
    writeback: bool | None = None


class MethodMineSequenceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: MineSeqAlgorithm | None = None
    as_claim: bool | None = None
    min_support: float | None = None
    sequences: list[list[str]] = Field(default_factory=list)
    source: SequenceSource | None = None
    writeback: bool | None = None


class MethodMineSubgraphParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: SubgraphAlgorithm | None = None
    as_claim: bool | None = None
    label: str | None = None
    max_edges: Annotated[int, Field(ge=0)] | None = None
    min_support: float | None = None
    writeback: bool | None = None


class MethodMineTextParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: TextAlgorithm | None = None
    alpha: float | None = None
    as_claim: bool | None = None
    beta: float | None = None
    docs: list[list[str]] = Field(default_factory=list)
    iterations: Annotated[int, Field(ge=0)] | None = None
    k: Annotated[int, Field(ge=0)] | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    source: TextSource | None = None
    top_n: Annotated[int, Field(ge=0)] | None = None
    writeback: bool | None = None


class MethodMiningPipelineCompareParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    version_a: Annotated[int, Field(ge=0)]
    version_b: Annotated[int, Field(ge=0)]


class MethodMiningPipelineEvaluateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    source: GraphSource | None = None
    version: Annotated[int, Field(ge=0)] | None = None
    x: list[list[float]] = Field(default_factory=list)
    y: list[int] = Field(default_factory=list)


class MethodMiningPipelinePredictParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    source: GraphSource | None = None
    version: Annotated[int, Field(ge=0)] | None = None
    writeback: bool | None = None
    x: list[list[float]] = Field(default_factory=list)


class MethodMiningPipelineServeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    version: Annotated[int, Field(ge=0)]


class MethodPageRankParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    damping: float
    iterations: Annotated[int, Field(ge=0)]
    node_ids: list[str] | None = None


class MethodPersonalizedPageRankParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    damping: float
    iterations: Annotated[int, Field(ge=0)]
    seed_nodes: list[MethodPersonalizedPageRankParamsSeedNodesItem]


class MethodResolveCandidatesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    merge_threshold: float
    node_type: str | None = None
    sim_threshold: float


class MethodRunUdfParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    input: _EgOctets


class MethodVf2SubgraphMatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_results: Annotated[int, Field(ge=0)] | None = None
    max_steps: Annotated[int, Field(ge=0)] | None = None
    pattern_graph_name: str


class MineAlgorithm(str, Enum):
    FPGROWTH = "fpgrowth"
    APRIORI = "apriori"
    ECLAT = "eclat"


class MineSeqAlgorithm(str, Enum):
    PREFIXSPAN = "prefixspan"
    GSP = "gsp"


class MotifCountsRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    directed_cycle3: Annotated[int, Field(ge=0)]
    triangle: Annotated[int, Field(ge=0)]
    wedge: Annotated[int, Field(ge=0)]


class MotifMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    motifs: MotifCountsRow
    n_host_edges: Annotated[int, Field(ge=0)]
    n_host_nodes: Annotated[int, Field(ge=0)]
    written_back: Annotated[int, Field(ge=0)]


class OntologyGapMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gaps: list[OntologyGapRow]
    n_classes: Annotated[int, Field(ge=0)]
    n_gaps: Annotated[int, Field(ge=0)]
    written_back: Annotated[int, Field(ge=0)]


class OntologyGapRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(..., alias="class")
    kind: str
    severity: float


class OntologyMatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str
    mcp_server: str
    node_type: str
    score: float
    term: str


class OptimizationResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_return: float
    expected_volatility: float
    method: str
    sharpe_ratio: float
    weights: list[float]


class PCAResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    components: list[list[float]]
    explained_variance: list[float]
    explained_variance_ratio: list[float]
    transformed: list[list[float]]


class PairsSignalResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_z: float
    hedge_ratio: float
    side: str
    x: str
    y: str
    z_score: float


class ParallelRelationRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a: str
    b: str


class PatternEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: Annotated[int, Field(ge=0)] = Field(..., alias="from")
    label: str
    to: Annotated[int, Field(ge=0)]


class PipelineComparison(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm_a: str
    algorithm_b: str
    diff: Any
    metrics_a: Any
    metrics_b: Any
    name: str
    version_a: Annotated[int, Field(ge=0)]
    version_b: Annotated[int, Field(ge=0)]


class PipelineEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: str
    metrics: Any
    n: Annotated[int, Field(ge=0)]
    name: str
    version: Annotated[int, Field(ge=0)]


class PipelinePredictionClassify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["classify"]


class PipelinePredictionEstimator(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["estimator"]


class PipelinePredictionGraphlearn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["graphlearn"]


PipelinePrediction = Annotated[
    PipelinePredictionClassify
    | PipelinePredictionEstimator
    | PipelinePredictionGraphlearn,
    Field(discriminator="family"),
]


class PipelineServeResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_id: str
    name: str
    served: bool
    version: Annotated[int, Field(ge=0)]


class PipelineTrainResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    classes: Any
    family: str
    metrics: Any
    model_id: str
    n_features: Annotated[int, Field(ge=0)]
    n_test: Annotated[int, Field(ge=0)]
    n_train: Annotated[int, Field(ge=0)]
    name: str
    version: Annotated[int, Field(ge=0)]
    written_back: bool


class PosteriorCredibleInterval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lower: float
    upper: float


class PredictedLink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dst: str
    score: float
    src: str


class ProcessMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    causal: list[CausalRelationRow]
    dfg: list[DirectlyFollowsRow]
    end_activities: list[str]
    n_activities: Annotated[int, Field(ge=0)]
    n_traces: Annotated[int, Field(ge=0)]
    parallel: list[ParallelRelationRow]
    start_activities: list[str]
    written_back: Annotated[int, Field(ge=0)]


class QueueSignal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask_fill_time: list[float]
    bid_fill_time: list[float]
    skew: list[float]


class Quote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ask: float
    bid: float
    half_spread: float
    reservation: float
    withdraw: bool


class ReduceAlgorithm(str, Enum):
    SVD = "svd"
    LDA = "lda"
    UMAP = "umap"
    TSNE = "tsne"


class ReducedRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coords: list[float]
    id: RowRef


class ReductionMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    n_components: Annotated[int, Field(ge=0)]
    n_rows: Annotated[int, Field(ge=0)]
    rows: list[ReducedRow]
    singular_values: list[float] | None = None
    written_back: Annotated[int, Field(ge=0)]


class RegimeChainResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    current_state: Annotated[int, Field(ge=0)]
    forecast: list[float]
    hit_rate: float
    horizon: Annotated[int, Field(ge=0)]
    probabilities: list[list[float]]
    solver_status: str
    states: list[str]
    threshold: float
    transitions: Annotated[int, Field(ge=0)]


class RegressionResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coefficients: list[float]
    intercept: float
    r_squared: float
    residuals: list[float]


class RetrievalQualityMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    f1: float
    k: Annotated[int, Field(ge=0)]
    mrr: float
    n_queries: Annotated[int, Field(ge=0)]
    ndcg_at_k: float
    precision_at_k: float
    recall_at_k: float
    written_back: Annotated[int, Field(ge=0)]


class RetrievalTraceSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    relevant: list[str]
    retrieved: list[str]


class RiskMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calmar_ratio: float
    cvar_95: float
    cvar_99: float
    downside_deviation: float
    max_drawdown: float
    sortino_ratio: float
    var_95: float
    var_99: float
    volatility: float


class RiskModelShare(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["share"]


class RiskModelNoisyOr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["noisy_or"]


class RiskModelIndependentCascade(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["independent_cascade"]


RiskModel = Annotated[
    RiskModelShare | RiskModelNoisyOr | RiskModelIndependentCascade,
    Field(discriminator="kind"),
]


class RootCauseCandidateRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hops: Annotated[int, Field(ge=0)]
    node: str
    score: float


class RootCauseMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    best: str | None = None
    candidates: list[RootCauseCandidateRow]
    symptom: str
    written_back: Annotated[int, Field(ge=0)]


class SabrFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: float
    beta: float
    converged: bool
    nu: float
    rho: float
    rmse: float


class SequenceMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_patterns: Annotated[int, Field(ge=0)]
    n_sequences: Annotated[int, Field(ge=0)]
    patterns: list[SequentialPatternRow]
    written_back: Annotated[int, Field(ge=0)]


class SequenceSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    direction: str | None = None
    item_field: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    node_label: str
    relation: str | None = None


class SequentialPatternRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    items: list[str]
    support: float


class SettlementLegResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor: int
    from_: str = Field(..., alias="from")
    sequence: Annotated[int, Field(ge=0)]
    to: str


class SpreadReversion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    signal: list[float]
    zscore: list[float]


class SubgraphAlgorithm(str, Enum):
    GSPAN = "gspan"
    MOTIF = "motif"


class SubgraphPatternRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    edges: list[PatternEdge]
    nodes: list[str]
    support: float


class SurveillanceRisk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cumulative_suspicion: float
    detection_hazard: float
    informed_share: float
    kyle_lambda: float
    legal_risk_score: float
    stealth_ratio: float


class SvmKernel(str, Enum):
    RBF = "rbf"
    LINEAR = "linear"


class TermWeight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    term: str
    weight: float


class TextAlgorithm(str, Enum):
    TFIDF = "tfidf"
    LDA = "lda"
    NMF = "nmf"


class TextMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str | None = None
    doc_terms: list[DocTerms]
    doc_topics: list[list[float]]
    n_docs: Annotated[int, Field(ge=0)]
    topics: list[TopicTerms]
    written_back: Annotated[int, Field(ge=0)]


class TextSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str
    limit: Annotated[int, Field(ge=0)] | None = None
    node_label: str


class TopicTerms(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    terms: list[TermWeight]
    topic_id: Annotated[int, Field(ge=0)]


class TrainTestSplitResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    x_test: list[list[float]]
    x_train: list[list[float]]
    y_test: list[float]
    y_train: list[float]


class TransactionSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    direction: str | None = None
    item_field: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    node_label: str
    relation: str | None = None


class Vf2MatchResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    matches: list[dict[str, str]]
    truncated: bool


class YearData(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cfo: float
    cogs: float
    current_assets: float
    current_liabilities: float
    depreciation: float
    ebit: float
    long_term_debt: float
    market_cap: float
    net_income: float
    ppe_net: float
    receivables: float
    retained_earnings: float
    sales: float
    sga: float
    shares: float
    total_assets: float
    total_liabilities: float


AnomalyAlgorithm = (
    str
    | Literal["matrix_profile_discord"]
    | Literal["zscore"]
    | Literal["isoforest"]
    | Literal["lof"]
    | Literal["ocsvm"]
)


BatchL2NormalizeResult = list[list[float]]


BetweennessCentralityResultValueItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


BetweennessCentralityResult = list[BetweennessCentralityResultValueItem]


CommunityDetectEphemeralResult = list[list[str]]


ComputeSimilarityEdgesResultValueItem = Annotated[
    tuple[str, str, float],
    Field(
        min_length=3,
        max_length=3,
    ),
]


ComputeSimilarityEdgesResult = list[ComputeSimilarityEdgesResultValueItem]


ConnectedComponentsResult = list[list[str]]


DegreeCentralityAllResultValueItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


DegreeCentralityAllResult = list[DegreeCentralityAllResultValueItem]


DsLogSoftmaxResult = list[float]


DsPredictEstimatorResult = list[float]


DsSgdStepResult = list[float]


DsSoftmaxResult = list[float]


FinanceAlphaCombinationEngineResult = list[float]


FinanceCombineAlphasResult = list[float]


FinanceCrossSectionalRankResult = list[list[float]]


FinanceDrawdownSeriesResult = list[float]


FinanceFactorRankResult = list[FactorRecordResult]


FinanceMarkovTransitionMatrixResult = list[list[float]]


FinanceMatchOrdersResult = list[Fill]


FinanceMeanReversionResult = list[float]


FinanceMicropriceSeriesResult = list[float]


FinanceMomentumResult = list[float]


FinanceOfiSeriesResult = list[float]


FinanceOrderBookImbalanceResult = list[float]


FinancePairsTradingResult = list[float]


FinanceRealizedVolTickResult = list[float]


FinanceSabrSmileResult = list[float]


FinanceSettlementChainResult = list[SettlementLegResult]


FinanceSignalDecayResult = list[float]


FinanceStressTestResult = list[float]


FinanceTwapResultValueItemItem0 = Annotated[int, Field(ge=0)]


FinanceTwapResultValueItem = Annotated[
    tuple[FinanceTwapResultValueItemItem0, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


FinanceTwapResult = list[FinanceTwapResultValueItem]


FinanceVwapResultValueItemItem0 = Annotated[int, Field(ge=0)]


FinanceVwapResultValueItem = Annotated[
    tuple[FinanceVwapResultValueItemItem0, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


FinanceVwapResult = list[FinanceVwapResultValueItem]


FindCycleResult = list[str] | None


GetBlastRadiusResult = list[str]


GraphColoringResultValueItemItem1 = Annotated[int, Field(ge=0)]


GraphColoringResultValueItem = Annotated[
    tuple[str, GraphColoringResultValueItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


GraphColoringResult = list[GraphColoringResultValueItem]


MatchOntologyTermsResult = list[OntologyMatch]


MethodCommunityDetectEphemeralParamsEdgesItem = Annotated[
    tuple[str, str, float],
    Field(
        min_length=3,
        max_length=3,
    ),
]


MethodGraphLearnPredictParamsCandidatePairsItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodGraphLearnPredictParamsCandidatePairsItemInline = (
    MethodGraphLearnPredictParamsCandidatePairsItem
)


MethodGraphLearnPredictParamsCandidatePairs = list[
    MethodGraphLearnPredictParamsCandidatePairsItemInline
]


MethodMineRiskPropagationParamsEdgesItem = Annotated[
    tuple[str, str, float],
    Field(
        min_length=3,
        max_length=3,
    ),
]


MethodMineRootCauseParamsEdgesItem = Annotated[
    tuple[str, str, float],
    Field(
        min_length=3,
        max_length=3,
    ),
]


MethodPersonalizedPageRankParamsSeedNodesItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MinimumSpanningTreeResultValueItem = Annotated[
    tuple[str, str, float],
    Field(
        min_length=3,
        max_length=3,
    ),
]


MinimumSpanningTreeResult = list[MinimumSpanningTreeResultValueItem]


PersonalizedPageRankResultValueItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


PersonalizedPageRankResult = list[PersonalizedPageRankResultValueItem]


ResolveCandidatesResult = list[MergeProposal]


RowRef = str | Annotated[int, Field(ge=0)]


StronglyConnectedComponentsResult = list[list[str]]


SubgraphMiningResult = GspanMiningResult | MotifMiningResult


TopologicalSortResult = list[str]


class AttributionBreakdown(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_return: float
    allocation: float
    groups: list[GroupEffect]
    interaction: float
    selection: float


class GroupEffect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    allocation: float
    group: str
    interaction: float
    selection: float


class GroupInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: str
    r_b: float
    r_p: float
    w_b: float
    w_p: float


class OrderReceiptGetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal_id: str


class MethodFinanceOrderReceiptGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: OrderReceiptGetRequest


class MethodFinancePatternClassifyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    close: list[float]
    high: list[float]
    low: list[float]
    open: list[float]


class MethodFinanceProfitAttributionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    groups: list[GroupInput]


class MethodGraphLearnPredictNaryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_graph_revision: Annotated[int, Field(ge=0)] | None = None
    request: NaryRequest
    source: GraphSource


class MethodWalletKeyTrustGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    account_id: str
    network_id: str
    wallet_id: str


class NaryEvidenceClass(str, Enum):
    OBSERVED_NEIGHBOURHOOD = "observed_neighbourhood"
    INDUCTIVE_INFERENCE = "inductive_inference"


class NaryHypothesis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_class: NaryEvidenceClass
    graph_revision: Annotated[int, Field(ge=0)]
    model_revision: str
    policy_revision: Annotated[int, Field(ge=0)]
    score_q16: Annotated[int, Field(ge=0)]
    source_ids: list[str]
    tuple: list[str]


class NaryPrediction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hypotheses: list[NaryHypothesis]
    n_hypotheses: Annotated[int, Field(ge=0)]
    request_digest: str


class NaryRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: list[list[str]]
    model: Any
    relation_constraints: list[str] = Field(default_factory=list)
    top_k: Annotated[int, Field(ge=0)] | None = None


class PatternKind(str, Enum):
    HAMMER = "hammer"
    SHOOTING_STAR = "shooting_star"
    BULLISH_ENGULFING = "bullish_engulfing"
    BEARISH_ENGULFING = "bearish_engulfing"
    DOJI = "doji"
    INSIDE_BAR = "inside_bar"


class PatternMatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    index: Annotated[int, Field(ge=0)]
    kind: PatternKind
    strength: float


class WalletKeyTrust(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    account_id: str
    key_id: str
    network_id: str
    public_key: str
    revoked: bool | None = None
    signer_ref: str
    tenant_id: str
    trust_revision: Annotated[int, Field(ge=0)]
    valid_from: str
    valid_until: str | None = None
    wallet_id: str


FinanceFactorRecordResult = list[FactorRecordResult]


FinancePatternClassifyResult = list[PatternMatch]


class MethodFinanceAccountProjectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    account: str
    as_of: str
    base_currency: str
    basis_policy: str
    known_at: str


class MethodFinancePerformanceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    account: str
    as_of: str
    base_currency: str
    benchmark: str | None = None
    known_at: str
    method: str
    range: str
